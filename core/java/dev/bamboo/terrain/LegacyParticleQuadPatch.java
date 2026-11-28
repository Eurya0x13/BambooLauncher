package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/**
 * Reuses camera-rotated corners while preserving the chained particle vertex writer.
 *
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc1.16.5-0.2.0/src/main/java/me/jellysquid/mods/sodium/mixin/features/particle/fast_render/MixinBillboardParticle.java">Sodium's legacy billboard renderer</a>
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc1.21.4-0.6.13/common/src/main/java/net/caffeinemc/mods/sodium/mixin/features/render/particle/SingleQuadParticleMixin.java">Sodium's particle corner preparation</a>
 */
final class LegacyParticleQuadPatch {
    static final String PARTICLE = "net/minecraft/client/particle/SingleQuadParticle";
    private static final String CONSUMER = "com/mojang/blaze3d/vertex/VertexConsumer";
    private static final String CAMERA = "net/minecraft/client/Camera";
    private static final String MOJANG_MATH = "com/mojang/math/";
    private static final String JOML_VECTOR = "org/joml/Vector3f";
    private static final String JOML_QUATERNION = "org/joml/Quaternionf";
    private static final String SCRATCH = "dev/bamboo/terrain/ParticleQuadScratch";
    private static final String PREPARE = "bamboo$poseParticleCorners";
    private static final int[] CORNER_X = {-1, -1, 1, 1};
    private static final int[] CORNER_Y = {-1, 1, 1, -1};
    private static final String[] AXES = {"x", "y", "z"};

    private final AtlasMappings names;
    private final ClassNode particle;
    private final String vector;
    private final String quaternion;
    private final boolean joml;

    private LegacyParticleQuadPatch(AtlasMappings names, ClassNode particle, String vector) {
        this.names = names;
        this.particle = particle;
        this.vector = vector;
        joml = vector.equals(JOML_VECTOR);
        quaternion = joml ? JOML_QUATERNION : names.type(MOJANG_MATH + "Quaternion");
    }

    static boolean apply(AtlasMappings names, ClassNode particle) {
        String render = "(L" + names.type(CONSUMER) + ";L" + names.type(CAMERA) + ";F)V";
        if (particle.methods.stream().anyMatch(method -> PREPARE.equals(method.name))) return false;
        for (MethodNode method : particle.methods) {
            if (!render.equals(method.desc) || !method.tryCatchBlocks.isEmpty() || (method.access & ACC_STATIC) != 0
                    || !"render".equals(names.member(particle.name, method.name, method.desc))) continue;
            List<AbstractInsnNode> code = new ArrayList<>();
            for (AbstractInsnNode insn : method.instructions) if (insn.getOpcode() >= 0) code.add(insn);
            for (int i = 1; i + 40 < code.size(); i++) {
                AbstractInsnNode array = code.get(i);
                if (array.getOpcode() != ANEWARRAY || code.get(i - 1).getOpcode() != ICONST_4) continue;
                String vector = ((TypeInsnNode) array).desc;
                if (vector.equals(JOML_VECTOR) || vector.equals(names.type(MOJANG_MATH + "Vector3f"))) {
                    return new LegacyParticleQuadPatch(names, particle, vector).install(method, code, i - 1);
                }
            }
        }
        return BillboardParticlePatch.apply(names, particle);
    }

    private boolean install(MethodNode method, List<AbstractInsnNode> code, int start) {
        int at = start + 2;
        for (int i = 0; i < 4; i++, at += 9) {
            if (code.get(at).getOpcode() != DUP || code.get(at + 1).getOpcode() != ICONST_0 + i
                    || code.get(at + 2).getOpcode() != NEW || !vector.equals(((TypeInsnNode) code.get(at + 2)).desc)
                    || code.get(at + 3).getOpcode() != DUP || !constant(code.get(at + 4), CORNER_X[i])
                    || !constant(code.get(at + 5), CORNER_Y[i]) || code.get(at + 6).getOpcode() != FCONST_0
                    || !call(code.get(at + 7), vector, "<init>", "(FFF)V") || code.get(at + 8).getOpcode() != AASTORE) {
                return false;
            }
        }
        int vertices = local(code.get(at++), ASTORE);
        if (vertices < 0 || local(code.get(at), ALOAD) != 0 || local(code.get(at + 1), FLOAD) != 3
                || !call(code.get(at + 2), particle.name, "getQuadSize", "(F)F")) return false;
        int sizeCall = at;
        int size = local(code.get(at + 3), FSTORE);
        at += 4;
        if (size < 0 || code.get(at++).getOpcode() != ICONST_0) return false;
        int counter = local(code.get(at++), ISTORE);
        AbstractInsnNode header = code.get(at);
        if (counter < 0 || local(code.get(at++), ILOAD) != counter || code.get(at++).getOpcode() != ICONST_4
                || code.get(at).getOpcode() != IF_ICMPGE) return false;
        JumpInsnNode exit = (JumpInsnNode) code.get(at++);
        if (local(code.get(at++), ALOAD) != vertices || local(code.get(at++), ILOAD) != counter
                || code.get(at++).getOpcode() != AALOAD) return false;
        int point = local(code.get(at++), ASTORE);
        if (point < 0 || local(code.get(at++), ALOAD) != point || local(code.get(at), ALOAD) < 0) return false;
        int rotationStart = at++;
        if (code.get(at) instanceof FieldInsnNode) {
            FieldInsnNode field = (FieldInsnNode) code.get(at++);
            if (local(code.get(rotationStart), ALOAD) != 0 || field.getOpcode() != GETFIELD
                    || !particle.name.equals(field.owner) || !field.desc.equals("L" + quaternion + ";")
                    || particle.fields.stream().noneMatch(f -> field.name.equals(f.name)
                            && field.desc.equals(f.desc) && (f.access & ACC_FINAL) != 0)) return false;
        }
        List<AbstractInsnNode> rotation = code.subList(rotationStart, at);
        String result = joml ? "L" + vector + ";" : "V";
        String quaternionArg = joml ? "Lorg/joml/Quaternionfc;" : "L" + quaternion + ";";
        if (!call(code.get(at), vector, joml ? "rotate" : "transform", "(" + quaternionArg + ")" + result)) return false;
        MethodInsnNode rotate = (MethodInsnNode) code.get(at++);
        if (joml && code.get(at++).getOpcode() != POP) return false;
        if (local(code.get(at++), ALOAD) != point || local(code.get(at++), FLOAD) != size
                || !call(code.get(at++), vector, "mul", "(F)" + result)) return false;
        if (joml && code.get(at++).getOpcode() != POP) return false;
        if (local(code.get(at++), ALOAD) != point || local(code.get(at++), FLOAD) != 5 || local(code.get(at++), FLOAD) != 6
                || local(code.get(at++), FLOAD) != 7 || !call(code.get(at++), vector, "add", "(FFF)" + result)) return false;
        if (joml && code.get(at++).getOpcode() != POP) return false;
        if (!(code.get(at) instanceof IincInsnNode) || ((IincInsnNode) code.get(at)).var != counter
                || ((IincInsnNode) code.get(at++)).incr != 1 || code.get(at).getOpcode() != GOTO
                || next(((JumpInsnNode) code.get(at++)).label) != header || next(exit.label) != code.get(at)) return false;

        List<AbstractInsnNode> positions = new ArrayList<>();
        MethodInsnNode[] readAxis = new MethodInsnNode[3];
        for (int i = at; i < code.size(); i++) {
            AbstractInsnNode instruction = code.get(i);
            if (instruction instanceof JumpInsnNode || instruction instanceof LookupSwitchInsnNode
                    || instruction instanceof TableSwitchInsnNode || instruction.getOpcode() == ATHROW
                    || (instruction.getOpcode() == RETURN && i != code.size() - 1)) return false;
            if (local(instruction, ALOAD) != vertices) continue;
            int position = positions.size();
            if (position >= 12 || i + 3 >= code.size() || code.get(i + 1).getOpcode() != ICONST_0 + position / 3
                    || code.get(i + 2).getOpcode() != AALOAD || !call(code.get(i + 3), vector, AXES[position % 3], "()F")) {
                return false;
            }
            readAxis[position % 3] = (MethodInsnNode) code.get(i + 3);
            positions.add(instruction);
        }
        if (positions.size() != 12 || code.get(code.size() - 1).getOpcode() != RETURN) return false;

        String descriptor = "(L" + quaternion + ";FFFF)[F";
        MethodNode prepare = prepare(descriptor, rotate, readAxis);
        if (prepare == null) return false;
        int saved = method.maxLocals;
        method.maxLocals += 13;
        LabelNode vanilla = new LabelNode();
        InsnList fast = new InsnList();
        cloneAll(fast, rotation);
        fast.add(new VarInsnNode(ASTORE, saved));
        fast.add(new VarInsnNode(ALOAD, saved));
        fast.add(new JumpInsnNode(IFNULL, vanilla));
        fast.add(new VarInsnNode(ALOAD, saved));
        fast.add(new MethodInsnNode(INVOKEVIRTUAL, "java/lang/Object", "getClass", "()Ljava/lang/Class;", false));
        fast.add(new LdcInsnNode(Type.getObjectType(quaternion)));
        fast.add(new JumpInsnNode(IF_ACMPNE, vanilla));
        fast.add(new VarInsnNode(ALOAD, saved));
        for (int slot = 5; slot <= 7; slot++) fast.add(new VarInsnNode(FLOAD, slot));
        cloneAll(fast, code.subList(sizeCall, sizeCall + 3));
        fast.add(new MethodInsnNode(INVOKESTATIC, particle.name, PREPARE, descriptor, false));
        fast.add(new VarInsnNode(ASTORE, saved));
        for (int i = 0; i < 12; i++) {
            fast.add(new VarInsnNode(ALOAD, saved));
            fast.add(new IntInsnNode(BIPUSH, i));
            fast.add(new InsnNode(FALOAD));
            fast.add(new VarInsnNode(FSTORE, saved + 1 + i));
        }
        // Copy the same vertex calls and arguments. Snapshot positions before any consumer or sprite callback.
        int position = 0;
        for (int i = at; i < code.size(); i++) {
            if (position < positions.size() && code.get(i) == positions.get(position)) {
                fast.add(new VarInsnNode(FLOAD, saved + 1 + position++));
                i += 3;
            } else {
                fast.add(copy(code.get(i)));
            }
        }
        fast.add(vanilla);
        method.instructions.insertBefore(code.get(start), fast);
        particle.methods.add(prepare);
        return true;
    }

    private MethodNode prepare(String desc, MethodInsnNode rotate, MethodInsnNode[] getters) {
        String[] quaternionAxes = joml ? new String[] {"x", "y", "z", "w"} : new String[] {"i", "j", "k", "r"};
        MethodNode out = new MethodNode(ACC_PRIVATE | ACC_STATIC | ACC_SYNTHETIC, PREPARE, desc, null, null);
        out.visitMethodInsn(INVOKESTATIC, SCRATCH, "current", "()L" + SCRATCH + ";", false);
        out.visitVarInsn(ASTORE, 5);
        out.visitVarInsn(ALOAD, 5);
        out.visitLdcInsn(Type.getObjectType(quaternion));
        for (String axis : quaternionAxes) {
            out.visitVarInsn(ALOAD, 0);
            String getter = quaternionGetter(axis);
            if (getter == null) return null;
            out.visitMethodInsn(INVOKEVIRTUAL, quaternion, getter, "()F", false);
        }
        out.visitMethodInsn(INVOKEVIRTUAL, SCRATCH, "reuse", "(Ljava/lang/Class;FFFF)Z", false);
        LabelNode cached = new LabelNode();
        out.instructions.add(new JumpInsnNode(IFNE, cached));
        out.visitVarInsn(ALOAD, 5);
        out.visitFieldInsn(GETFIELD, SCRATCH, "rotated", "[F");
        out.visitVarInsn(ASTORE, 6);
        for (int corner = 0; corner < 4; corner++) {
            out.visitTypeInsn(NEW, vector);
            out.visitInsn(DUP);
            out.visitLdcInsn((float) CORNER_X[corner]);
            out.visitLdcInsn((float) CORNER_Y[corner]);
            out.visitInsn(FCONST_0);
            out.visitMethodInsn(INVOKESPECIAL, vector, "<init>", "(FFF)V", false);
            out.visitVarInsn(ASTORE, 7);
            out.visitVarInsn(ALOAD, 7);
            out.visitVarInsn(ALOAD, 0);
            out.instructions.add(copy(rotate));
            if (joml) out.visitInsn(POP);
            for (int axis = 0; axis < 3; axis++) {
                out.visitVarInsn(ALOAD, 6);
                out.visitIntInsn(BIPUSH, 3 * corner + axis);
                out.visitVarInsn(ALOAD, 7);
                out.instructions.add(copy(getters[axis]));
                out.visitInsn(FASTORE);
            }
        }
        out.visitVarInsn(ALOAD, 5);
        out.visitInsn(ICONST_1);
        out.visitFieldInsn(PUTFIELD, SCRATCH, "valid", "Z");
        out.instructions.add(cached);
        out.visitVarInsn(ALOAD, 5);
        for (int slot = 1; slot <= 4; slot++) out.visitVarInsn(FLOAD, slot);
        out.visitMethodInsn(INVOKEVIRTUAL, SCRATCH, "position", "(FFFF)[F", false);
        out.visitInsn(ARETURN);
        return out;
    }

    private String quaternionGetter(String symbol) {
        return joml ? symbol : names.runtimeMember(quaternion, symbol, "()F");
    }

    private boolean call(AbstractInsnNode insn, String owner, String symbol, String desc) {
        if (!(insn instanceof MethodInsnNode)) return false;
        MethodInsnNode call = (MethodInsnNode) insn;
        return call.owner.equals(owner) && call.desc.equals(desc) && symbol.equals(
                owner.startsWith("org/joml/") || symbol.equals("<init>") ? call.name : names.member(owner, call.name, desc));
    }

    private static int local(AbstractInsnNode insn, int opcode) {
        return insn.getOpcode() == opcode && insn instanceof VarInsnNode ? ((VarInsnNode) insn).var : -1;
    }

    private static boolean constant(AbstractInsnNode insn, float value) {
        return value == 1 && insn.getOpcode() == FCONST_1
                || insn instanceof LdcInsnNode && Float.valueOf(value).equals(((LdcInsnNode) insn).cst);
    }

    private static void cloneAll(InsnList out, List<AbstractInsnNode> instructions) {
        for (AbstractInsnNode insn : instructions) out.add(copy(insn));
    }

    private static AbstractInsnNode copy(AbstractInsnNode insn) {
        return insn.clone(Collections.emptyMap());
    }

    private static AbstractInsnNode next(AbstractInsnNode insn) {
        do insn = insn.getNext(); while (insn != null && insn.getOpcode() < 0);
        return insn;
    }
}
