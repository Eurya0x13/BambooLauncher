package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Label;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/**
 * Writes each quad as one contiguous append to the game's particle buffer.
 *
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc1.21.4-0.6.13/common/src/main/java/net/caffeinemc/mods/sodium/mixin/features/render/particle/SingleQuadParticleMixin.java">Sodium's individual particle renderer</a>
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc26.3-0.9.3/common/src/main/java/net/caffeinemc/mods/sodium/mixin/features/render/particle/QuadParticleRenderStateMixin.java">Sodium's batched particle renderer</a>
 */
final class ParticleQuadPatch {
    private static final String VERTEX = "com/mojang/blaze3d/vertex/";
    private static final String BUFFER = VERTEX + "BufferBuilder";
    private static final String STORAGE = VERTEX + "ByteBufferBuilder";
    private static final String CONSUMER = VERTEX + "VertexConsumer";
    private static final String DEFAULT_FORMAT = VERTEX + "DefaultVertexFormat";
    private static final String OLD_OWNER = "net/minecraft/client/particle/SingleQuadParticle";
    private static final String BATCHED_OWNER = "net/minecraft/client/renderer/state/level/QuadParticleRenderState";
    private static final String BATCHED_RENDER_STATE = "net/minecraft/client/renderer/state/QuadParticleRenderState";
    private static final String QUAT = "org/joml/Quaternionf";
    private static final String VECTOR = "org/joml/Vector3f";
    private static final String MEMORY = "org/lwjgl/system/MemoryUtil";
    private static final String RESERVE = "bamboo$reserveParticleQuad";
    private static final String WRITE = "bamboo$writeParticleVertex";
    private static final String SCRATCH = "bamboo$particleScratch";
    private static final String WRITE_DESC = "(JL" + QUAT + ";FFFFFFFFII)V";
    private static final int STRIDE = 28;
    private static final int[] CORNER_X = {1, 1, -1, -1};
    private static final int[] CORNER_Y = {-1, 1, 1, -1};
    private static final List<String> ATTRIBUTES = List.of("Position", "UV0", "Color", "UV2");
    private static final List<String> ELEMENTS = List.of("POSITION", "UV0", "COLOR", "UV2");
    private static final List<String> FORMATS = List.of("RGB32_FLOAT", "RG32_FLOAT", "RGBA8_UNORM", "RG16_SINT");

    private record Input(byte[] bytes, ClassReader reader, ClassNode node) {
        AtlasPatch.Replacement replacement(int flags) {
            var writer = new ClassWriter(reader, flags);
            node.accept(writer);
            return new AtlasPatch.Replacement(bytes, writer.toByteArray());
        }
    }

    private record Quad(MethodNode method, AbstractInsnNode entry, int quaternion, List<Object> locals,
                        List<List<AbstractInsnNode>> arguments, List<AbstractInsnNode> color) {}

    private final AtlasMappings names;
    private final AtlasPatch.Classes classes;

    private ParticleQuadPatch(AtlasMappings names, AtlasPatch.Classes classes) {
        this.names = names;
        this.classes = classes;
    }

    static boolean apply(AtlasMappings names, AtlasPatch.Classes classes, Map<String, AtlasPatch.Replacement> patches)
            throws IOException {
        return new ParticleQuadPatch(names, classes).install(patches);
    }

    private boolean install(Map<String, AtlasPatch.Replacement> patches) throws IOException {
        Input buffer = read(BUFFER);
        if (buffer == null || patches.containsKey(buffer.node.name)) return false;
        Input particles = read(BATCHED_OWNER);
        if (particles == null) particles = read(BATCHED_RENDER_STATE);
        boolean batched = particles != null;
        if (!batched) particles = read(OLD_OWNER);
        boolean billboard = particles == null;
        if (billboard) particles = read(BillboardParticlePatch.PARTICLE);
        if (particles == null || patches.containsKey(particles.node.name)) return false;
        Quad quad = billboard ? null : find(particles.node, batched);
        if (quad == null) {
            if (batched) return false;
            boolean patched = billboard ? BillboardParticlePatch.apply(names, particles.node)
                    : LegacyParticleQuadPatch.apply(names, particles.node);
            if (!patched) return false;
            patches.put(particles.node.name, particles.replacement(ClassWriter.COMPUTE_FRAMES));
            return true;
        }
        if (!prepareBuffer(buffer.node)) return false;
        patch(buffer.node.name, quad, batched);
        var replacements = Map.of(buffer.node.name, buffer.replacement(ClassWriter.COMPUTE_MAXS),
                particles.node.name, particles.replacement(ClassWriter.COMPUTE_MAXS));
        patches.putAll(replacements);
        return true;
    }

    private Input read(String symbol) throws IOException {
        return readRuntime(names.type(symbol));
    }

    private Quad find(ClassNode owner, boolean batched) {
        String consumer = descriptor(CONSUMER);
        String rotated = batched ? "(" + consumer + "FFFFFFFFFFFFII)V" : "(" + consumer + descriptor(QUAT) + "FFFF)V";
        String vertex = "(" + consumer + descriptor(QUAT) + (batched ? "FFFFFFFFII)V" : "FFFFFFFFI)V");
        MethodNode render = method(owner, "renderRotatedQuad", rotated);
        MethodNode emit = method(owner, "renderVertex", vertex);
        if (render == null || emit == null || !straightLine(render) || !straightLine(emit)
                || (render.access & ACC_STATIC) != 0 || (emit.access & (ACC_PRIVATE | ACC_STATIC)) != ACC_PRIVATE
                || owner.methods.stream().anyMatch(m -> WRITE.equals(m.name))) return null;
        List<AbstractInsnNode> color = checkVertex(emit, batched);
        if (color == null) return null;

        List<AbstractInsnNode> code = code(render);
        int arguments = 1 + Type.getArgumentTypes(emit.desc).length;
        int start = code.size() - 1 - 4 * (arguments + 1);
        if (start < 0 || !(code.get(start + 2) instanceof VarInsnNode rotation) || rotation.getOpcode() != ALOAD) return null;
        List<Object> locals = argumentTypes(owner.name, render);
        if (!checkPrologue(code.subList(0, start), batched, rotation.var, locals)) return null;
        var corners = new ArrayList<List<AbstractInsnNode>>();
        for (int i = 0; i < 4; i++) {
            int offset = start + i * (arguments + 1);
            List<AbstractInsnNode> values = code.subList(offset, offset + arguments);
            if (!isCall(code.get(offset + arguments), owner.name, emit.name, emit.desc)
                    || !load(values.get(0), ALOAD, 0) || !load(values.get(1), ALOAD, 1)
                    || !load(values.get(2), ALOAD, rotation.var) || !constant(values.get(6), CORNER_X[i])
                    || !constant(values.get(7), CORNER_Y[i])) return null;
            for (int n = 3; n < arguments; n++) {
                if (n != 6 && n != 7 && values.get(n).getOpcode() != (n < 11 ? FLOAD : ILOAD)) return null;
            }
            corners.add(values);
        }
        return new Quad(render, code.get(start), rotation.var, locals, corners, color);
    }

    private List<AbstractInsnNode> checkVertex(MethodNode vertex, boolean batched) {
        List<AbstractInsnNode> code = code(vertex);
        String consumer = names.type(CONSUMER);
        String ref = descriptor(CONSUMER);
        int local = 1 + Type.getArgumentTypes(vertex.desc).length;
        int colorArguments = batched ? 1 : 8;
        if (code.size() != 31 + colorArguments || !(code.get(0) instanceof TypeInsnNode vector)
                || vector.getOpcode() != NEW || !VECTOR.equals(vector.desc) || code.get(1).getOpcode() != DUP
                || !load(code.get(2), FLOAD, 6) || !load(code.get(3), FLOAD, 7) || code.get(4).getOpcode() != FCONST_0
                || !isCall(code.get(5), VECTOR, "<init>", "(FFF)V") || !load(code.get(6), ALOAD, 2)
                || !isCall(code.get(7), VECTOR, "rotate", "(Lorg/joml/Quaternionfc;)Lorg/joml/Vector3f;")
                || !load(code.get(8), FLOAD, 8) || !isCall(code.get(9), VECTOR, "mul", "(F)L" + VECTOR + ";")
                || !load(code.get(10), FLOAD, 3) || !load(code.get(11), FLOAD, 4) || !load(code.get(12), FLOAD, 5)
                || !isCall(code.get(13), VECTOR, "add", "(FFF)L" + VECTOR + ";")
                || !load(code.get(14), ASTORE, local) || !load(code.get(15), ALOAD, 1)) return null;
        for (int i = 0; i < 3; i++) {
            if (!load(code.get(16 + 2 * i), ALOAD, local)
                    || !isCall(code.get(17 + 2 * i), VECTOR, "xyz".substring(i, i+1), "()F")) return null;
        }
        if (!consumerCall(code.get(22), consumer, "addVertex", "(FFF)" + ref)
                || !load(code.get(23), FLOAD, 9) || !load(code.get(24), FLOAD, 10)
                || !consumerCall(code.get(25), consumer, "setUv", "(FF)" + ref)
                || !consumerCall(code.get(26 + colorArguments), consumer, "setColor", (batched ? "(I)" : "(FFFF)") + ref)
                || !load(code.get(27 + colorArguments), ILOAD, batched ? 12 : 11)
                || !consumerCall(code.get(28 + colorArguments), consumer, "setLight", "(I)" + ref)
                || code.get(29 + colorArguments).getOpcode() != POP) return null;
        if (batched) return load(code.get(26), ILOAD, 11) ? List.of() : null;
        for (int i = 26; i < 34; i += 2) {
            if (!load(code.get(i), ALOAD, 0) || !(code.get(i+1) instanceof FieldInsnNode color)
                    || color.getOpcode() != GETFIELD || !color.desc.equals("F")) return null;
        }
        return code.subList(26, 34);
    }

    private boolean prepareBuffer(ClassNode buffer) throws IOException {
        MethodNode begin = method(buffer, "beginVertex", "()J");
        if (begin == null || method(buffer, "putRgba", "(JI)V") == null || method(buffer, "putPackedUv", "(JI)V") == null
                || buffer.fields.stream().anyMatch(f -> SCRATCH.equals(f.name))
                || buffer.methods.stream().anyMatch(m -> RESERVE.equals(m.name) || WRITE.equals(m.name))) return false;
        FieldNode backing = field(buffer, "buffer", descriptor(STORAGE));
        FieldNode vertices = field(buffer, "vertices", "I");
        FieldNode pointer = field(buffer, "vertexPointer", "J");
        FieldNode remaining = field(buffer, "elementsToFill", "I");
        FieldNode building = field(buffer, "building", "Z");
        FieldNode stride = field(buffer, "vertexSize", "I");
        FieldNode format = field(buffer, "format", null);
        FieldNode mode = field(buffer, "primitiveTopology", null);
        if (mode == null) mode = field(buffer, "mode", null);
        Input defaults = read(DEFAULT_FORMAT);
        Input storage = read(STORAGE);
        if (backing == null || vertices == null || pointer == null || remaining == null || building == null || stride == null
                || format == null || mode == null || defaults == null || storage == null) return false;
        FieldNode particle = field(defaults.node, "PARTICLE", format.desc);
        MethodNode reserve = method(storage.node, "reserve", "(I)J");
        String modeOwner = Type.getType(mode.desc).getInternalName();
        Input topology = readRuntime(modeOwner);
        FieldNode quads = topology == null ? null : field(topology.node, "QUADS", mode.desc);
        if (particle == null || reserve == null || quads == null || !particleFormat(defaults.node, particle)
                || (particle.access & ACC_STATIC) == 0 || (quads.access & ACC_STATIC) == 0
                || code(begin).stream().noneMatch(i -> isCall(i, storage.node.name, reserve.name, reserve.desc))) return false;
        MethodNode constructor = method(buffer, "<init>", "(" + backing.desc + mode.desc + format.desc + ")V");
        if (constructor == null || buffer.methods.stream().filter(m -> "<init>".equals(m.name)).count() != 1) return false;

        String owner = buffer.name;
        var check = new InsnList();
        // A builder has one format and topology throughout its lifetime.
        int matches = 0;
        for (var instruction : constructor.instructions.toArray()) if (instruction.getOpcode() == RETURN) matches++;
        if (matches != 1) return false;
        var skip = new LabelNode();
        check.add(new VarInsnNode(ALOAD, 0));
        check.add(access(GETFIELD, owner, format));
        check.add(access(GETSTATIC, defaults.node.name, particle));
        check.add(new JumpInsnNode(IF_ACMPNE, skip));
        check.add(new VarInsnNode(ALOAD, 0));
        check.add(access(GETFIELD, owner, stride));
        check.add(new IntInsnNode(BIPUSH, STRIDE));
        check.add(new JumpInsnNode(IF_ICMPNE, skip));
        check.add(new VarInsnNode(ALOAD, 0));
        check.add(access(GETFIELD, owner, mode));
        check.add(access(GETSTATIC, modeOwner, quads));
        check.add(new JumpInsnNode(IF_ACMPNE, skip));
        check.add(new VarInsnNode(ALOAD, 0));
        check.add(new TypeInsnNode(NEW, VECTOR));
        check.add(new InsnNode(DUP));
        check.add(new MethodInsnNode(INVOKESPECIAL, VECTOR, "<init>", "()V", false));
        check.add(new FieldInsnNode(PUTFIELD, owner, SCRATCH, "L" + VECTOR + ";"));
        check.add(skip);
        check.add(new FrameNode(F_FULL, 1, new Object[] { owner }, 0, null));
        List<AbstractInsnNode> code = code(constructor);
        constructor.instructions.insertBefore(code.get(code.size() - 1), check);
        buffer.fields.add(new FieldNode(ACC_PRIVATE | ACC_FINAL | ACC_SYNTHETIC, SCRATCH, "L" + VECTOR + ";", null, null));
        FieldNode max = field(buffer, "MAX_VERTEX_COUNT", "I");
        int limit = max != null && max.value instanceof Integer value ? value : Integer.MAX_VALUE;
        buffer.methods.add(reserveQuad(owner, storage.node.name, reserve, backing, vertices, pointer, remaining, building, limit));
        buffer.methods.add(writeVertex(buffer));
        return true;
    }

    private Input readRuntime(String owner) throws IOException {
        byte[] bytes = classes.read(owner);
        if (bytes == null) return null;
        var reader = new ClassReader(bytes);
        var node = new ClassNode();
        reader.accept(node, 0);
        return node.name.equals(owner) ? new Input(bytes, reader, node) : null;
    }

    private boolean particleFormat(ClassNode defaults, FieldNode particle) {
        MethodNode init = method(defaults, "<clinit>", "()V");
        if (init == null) return false;
        var labels = new ArrayList<String>();
        var types = new ArrayList<String>();
        var aliases = new HashMap<String, String>();
        List<AbstractInsnNode> code = code(init);
        for (int i = 0; i < code.size(); i++) {
            AbstractInsnNode instruction = code.get(i);
            if (instruction instanceof FieldInsnNode field && field.getOpcode() == PUTSTATIC && field.owner.equals(defaults.name)) {
                if (field.name.equals(particle.name) && field.desc.equals(particle.desc)) {
                    return labels.equals(ATTRIBUTES) && (types.equals(ELEMENTS) || types.equals(FORMATS));
                }
                if (i > 0 && field.desc.endsWith("/GpuFormat;") && code.get(i - 1) instanceof FieldInsnNode source
                        && source.getOpcode() == GETSTATIC && field.desc.equals(source.desc)) {
                    aliases.put(field.name, names.member(source.owner, source.name, source.desc));
                }
                labels.clear();
                types.clear();
            } else if (instruction instanceof LdcInsnNode constant && constant.cst instanceof String label) {
                labels.add(label);
                if (i + 1 < code.size() && code.get(i + 1) instanceof FieldInsnNode element && element.getOpcode() == GETSTATIC) {
                    types.add(element.owner.equals(defaults.name) ? aliases.get(element.name)
                            : names.member(element.owner, element.name, element.desc));
                }
            }
        }
        return false;
    }

    private static MethodNode reserveQuad(String owner, String storage, MethodNode reserve, FieldNode backing,
            FieldNode vertices, FieldNode pointer, FieldNode remaining, FieldNode building, int limit) {
        var out = new MethodNode(ACC_PUBLIC | ACC_SYNTHETIC, RESERVE, "()J", null, null);
        var fallback = new Label();
        out.visitVarInsn(ALOAD, 0);
        out.visitFieldInsn(GETFIELD, owner, SCRATCH, "L" + VECTOR + ";");
        out.visitJumpInsn(IFNULL, fallback);
        for (FieldNode status : List.of(building, remaining)) {
            out.visitVarInsn(ALOAD, 0);
            out.instructions.add(access(GETFIELD, owner, status));
            out.visitJumpInsn(status == building ? IFEQ : IFNE, fallback);
        }
        out.visitVarInsn(ALOAD, 0);
        out.instructions.add(access(GETFIELD, owner, vertices));
        out.visitLdcInsn(limit - 4);
        out.visitJumpInsn(IF_ICMPGT, fallback);
        out.visitVarInsn(ALOAD, 0);
        out.instructions.add(access(GETFIELD, owner, backing));
        out.visitIntInsn(BIPUSH, 4 * STRIDE);
        out.visitMethodInsn(INVOKEVIRTUAL, storage, reserve.name, reserve.desc, false);
        out.visitVarInsn(LSTORE, 1);
        out.visitVarInsn(ALOAD, 0);
        out.visitInsn(DUP);
        out.instructions.add(access(GETFIELD, owner, vertices));
        out.visitInsn(ICONST_4);
        out.visitInsn(IADD);
        out.instructions.add(access(PUTFIELD, owner, vertices));
        out.visitVarInsn(ALOAD, 0);
        address(out, 1, 3 * STRIDE);
        out.instructions.add(access(PUTFIELD, owner, pointer));
        out.visitVarInsn(LLOAD, 1);
        out.visitInsn(LRETURN);
        out.visitLabel(fallback);
        out.visitFrame(F_SAME, 0, null, 0, null);
        out.visitLdcInsn(-1L);
        out.visitInsn(LRETURN);
        return out;
    }

    private MethodNode writeVertex(ClassNode buffer) {
        var out = new MethodNode(ACC_PUBLIC | ACC_SYNTHETIC, WRITE, WRITE_DESC, null, null);
        out.visitVarInsn(ALOAD, 0);
        out.visitFieldInsn(GETFIELD, buffer.name, SCRATCH, "L" + VECTOR + ";");
        out.visitVarInsn(FLOAD, 7);
        out.visitVarInsn(FLOAD, 8);
        out.visitInsn(FCONST_0);
        out.visitMethodInsn(INVOKEVIRTUAL, VECTOR, "set", "(FFF)L" + VECTOR + ";", false);
        out.visitVarInsn(ALOAD, 3);
        out.visitMethodInsn(INVOKEVIRTUAL, VECTOR, "rotate", "(Lorg/joml/Quaternionfc;)Lorg/joml/Vector3f;", false);
        out.visitVarInsn(FLOAD, 9);
        out.visitMethodInsn(INVOKEVIRTUAL, VECTOR, "mul", "(F)L" + VECTOR + ";", false);
        for (int i = 4; i <= 6; i++) out.visitVarInsn(FLOAD, i);
        out.visitMethodInsn(INVOKEVIRTUAL, VECTOR, "add", "(FFF)L" + VECTOR + ";", false);
        out.visitVarInsn(ASTORE, 14);
        for (int i = 0; i < 3; i++) {
            address(out, 1, i * Float.BYTES);
            out.visitVarInsn(ALOAD, 14);
            out.visitMethodInsn(INVOKEVIRTUAL, VECTOR, "xyz".substring(i, i+1), "()F", false);
            out.visitMethodInsn(INVOKESTATIC, MEMORY, "memPutFloat", "(JF)V", false);
        }
        for (int i = 0; i < 2; i++) {
            address(out, 1, (3+i) * Float.BYTES);
            out.visitVarInsn(FLOAD, 10 + i);
            out.visitMethodInsn(INVOKESTATIC, MEMORY, "memPutFloat", "(JF)V", false);
        }
        address(out, 1, 20);
        out.visitVarInsn(ILOAD, 12);
        out.visitMethodInsn(INVOKESTATIC, buffer.name, method(buffer, "putRgba", "(JI)V").name, "(JI)V", false);
        address(out, 1, 24);
        out.visitVarInsn(ILOAD, 13);
        out.visitMethodInsn(INVOKESTATIC, buffer.name, method(buffer, "putPackedUv", "(JI)V").name, "(JI)V", false);
        out.visitInsn(RETURN);
        return out;
    }

    private void patch(String buffer, Quad quad, boolean batched) {
        int builder = quad.method.maxLocals;
        int base = builder + 1;
        int color = base + 2;
        quad.method.maxLocals = color + 1;
        var out = new MethodNode();
        var fallback = new Label();
        out.visitVarInsn(ALOAD, 1);
        out.visitTypeInsn(INSTANCEOF, buffer);
        out.visitJumpInsn(IFEQ, fallback);
        out.visitVarInsn(ALOAD, 1);
        out.visitMethodInsn(INVOKEVIRTUAL, "java/lang/Object", "getClass", "()Ljava/lang/Class;", false);
        out.visitLdcInsn(Type.getObjectType(buffer));
        out.visitJumpInsn(IF_ACMPNE, fallback);
        if (!batched) {
            out.visitVarInsn(ALOAD, quad.quaternion);
            out.visitJumpInsn(IFNULL, fallback);
            out.visitVarInsn(ALOAD, quad.quaternion);
            out.visitMethodInsn(INVOKEVIRTUAL, "java/lang/Object", "getClass", "()Ljava/lang/Class;", false);
            out.visitLdcInsn(Type.getObjectType(QUAT));
            out.visitJumpInsn(IF_ACMPNE, fallback);
        }
        out.visitVarInsn(ALOAD, 1);
        out.visitTypeInsn(CHECKCAST, buffer);
        out.visitInsn(DUP);
        out.visitVarInsn(ASTORE, builder);
        out.visitMethodInsn(INVOKEVIRTUAL, buffer, RESERVE, "()J", false);
        out.visitVarInsn(LSTORE, base);
        out.visitVarInsn(LLOAD, base);
        out.visitLdcInsn(-1L);
        out.visitInsn(LCMP);
        out.visitJumpInsn(IFEQ, fallback);
        if (!batched) {
            for (int i = 0; i < 4; i++) {
                out.instructions.add(quad.color.get(2*i).clone(Map.of()));
                out.instructions.add(quad.color.get(2*i+1).clone(Map.of()));
                out.visitLdcInsn(255f);
                out.visitInsn(FMUL);
                out.visitInsn(F2I);
                out.visitIntInsn(SIPUSH, 255);
                out.visitInsn(IAND);
                int shift = ((6 - i) % 4) * 8;
                if (shift != 0) {
                    out.visitIntInsn(BIPUSH, shift);
                    out.visitInsn(ISHL);
                }
                if (i != 0) out.visitInsn(IOR);
            }
            out.visitVarInsn(ISTORE, color);
        }
        for (int i = 0; i < 4; i++) {
            out.visitVarInsn(ALOAD, builder);
            address(out, base, i * STRIDE);
            var args = quad.arguments.get(i);
            for (int slot = 2; slot < args.size(); slot++) {
                if (!batched && slot == args.size() - 1) out.visitVarInsn(ILOAD, color);
                out.instructions.add(args.get(slot).clone(Map.of()));
            }
            out.visitMethodInsn(INVOKEVIRTUAL, buffer, WRITE, WRITE_DESC, false);
        }
        out.visitInsn(RETURN);
        out.visitLabel(fallback);
        out.visitFrame(F_FULL, quad.locals.size(), quad.locals.toArray(), 0, null);
        quad.method.instructions.insertBefore(quad.entry, out.instructions);
    }

    private static void address(MethodNode out, int slot, int offset) {
        out.visitVarInsn(LLOAD, slot);
        if (offset != 0) {
            out.visitLdcInsn((long) offset);
            out.visitInsn(LADD);
        }
    }

    private static List<Object> argumentTypes(String owner, MethodNode method) {
        var locals = new ArrayList<Object>();
        locals.add(owner);
        for (Type type : Type.getArgumentTypes(method.desc)) {
            locals.add(type.getSort() == Type.OBJECT ? type.getInternalName() : type.getSort() == Type.INT ? INTEGER : FLOAT);
        }
        return locals;
    }

    private static boolean checkPrologue(List<AbstractInsnNode> prefix, boolean batched, int rotation, List<Object> locals) {
        if (batched) {
            if (prefix.size() != 8 || !(prefix.get(0) instanceof TypeInsnNode type)
                    || type.getOpcode() != NEW || !QUAT.equals(type.desc) || prefix.get(1).getOpcode() != DUP
                    || !isCall(prefix.get(6), QUAT, "<init>", "(FFFF)V") || !load(prefix.get(7), ASTORE, rotation)
                    || rotation != locals.size()) return false;
            for (int i = 0; i < 4; i++) if (!load(prefix.get(2+i), FLOAD, 5+i)) return false;
            locals.add(QUAT);
            return true;
        }
        if (rotation != 2) return false;
        for (AbstractInsnNode instruction : prefix) {
            if (instruction instanceof IincInsnNode) return false;
            if (!(instruction instanceof VarInsnNode store) || store.getOpcode() < ISTORE || store.getOpcode() > ASTORE) continue;
            if (store.var != locals.size() || (store.getOpcode() != ISTORE && store.getOpcode() != FSTORE)) return false;
            locals.add(store.getOpcode() == ISTORE ? INTEGER : FLOAT);
        }
        return true;
    }

    private static boolean straightLine(MethodNode method) {
        List<AbstractInsnNode> code = code(method);
        return method.tryCatchBlocks.isEmpty() && !code.isEmpty() && code.get(code.size() - 1).getOpcode() == RETURN
                && code.stream().filter(i -> i.getOpcode() == RETURN).count() == 1
                && Arrays.stream(method.instructions.toArray()).noneMatch(i -> i instanceof JumpInsnNode || i instanceof FrameNode
                        || i instanceof TableSwitchInsnNode || i instanceof LookupSwitchInsnNode);
    }

    private String descriptor(String name) {
        return "L" + names.type(name) + ";";
    }

    private MethodNode method(ClassNode owner, String name, String desc) {
        return owner.methods.stream().filter(method -> desc.equals(method.desc)
                && name.equals(names.member(owner.name, method.name, method.desc))).findFirst().orElse(null);
    }

    private FieldNode field(ClassNode owner, String name, String desc) {
        return owner.fields.stream().filter(field -> (desc == null || desc.equals(field.desc))
                && name.equals(names.member(owner.name, field.name, field.desc))).findFirst().orElse(null);
    }

    private static FieldInsnNode access(int opcode, String owner, FieldNode field) {
        return new FieldInsnNode(opcode, owner, field.name, field.desc);
    }

    private static List<AbstractInsnNode> code(MethodNode method) {
        return Arrays.stream(method.instructions.toArray()).filter(i -> i.getOpcode() >= 0).toList();
    }

    private static boolean isCall(AbstractInsnNode i, String owner, String name, String desc) {
        return i instanceof MethodInsnNode call && call.owner.equals(owner) && call.name.equals(name) && call.desc.equals(desc);
    }

    private boolean consumerCall(AbstractInsnNode instruction, String owner, String name, String desc) {
        return instruction instanceof MethodInsnNode call && call.getOpcode() == INVOKEINTERFACE
                && call.owner.equals(owner) && call.desc.equals(desc) && name.equals(names.member(owner, call.name, call.desc));
    }

    private static boolean load(AbstractInsnNode i, int opcode, int slot) {
        return i instanceof VarInsnNode variable && variable.getOpcode() == opcode && variable.var == slot;
    }

    private static boolean constant(AbstractInsnNode instruction, int value) {
        return value == 1 ? instruction.getOpcode() == FCONST_1
                : instruction instanceof LdcInsnNode literal && Float.valueOf(-1f).equals(literal.cst);
    }
}
