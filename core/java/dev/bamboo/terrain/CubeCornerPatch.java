package dev.bamboo.terrain;

import static dev.bamboo.terrain.CubeCornerHooks.*;
import static org.objectweb.asm.Opcodes.*;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/**
 * Reuses the original position transform for corners shared by a cube's faces.
 *
 * @see <a href="https://github.com/CaffeineMC/sodium/blob/mc26.3-0.9.3/common/src/main/java/net/caffeinemc/mods/sodium/client/render/immediate/model/EntityRenderer.java">Sodium's cuboid vertex preparation</a>
 */
final class CubeCornerPatch {
    private static final String CORNERS = "bamboo$cubeCorners";
    private static final String PREPARE = "bamboo$prepareCubeCorners";
    private static final String VECTOR3 = "org/joml/Vector3f";
    private static final String MATRIX4 = "org/joml/Matrix4f";
    private static final int[] CORNER_AXES = { 0, 1, 3, 2, 4, 5, 7, 6 };
    private static final int[] AXIS_ENDPOINT = { 1, 3, 4 };
    private static final String VERTEX_CONSUMER = "com/mojang/blaze3d/vertex/VertexConsumer";
    private static final String BUFFER_BUILDER = "com/mojang/blaze3d/vertex/BufferBuilder";
    private static final String POSE = "com/mojang/blaze3d/vertex/PoseStack$Pose";

    private record Site(MethodNode compile, AbstractInsnNode start, AbstractInsnNode emit,
                        int vertex, int result, String vector, VarInsnNode destination) {}

    private record CornerTable(VarInsnNode matrix, FieldInsnNode polygons, List<List<AbstractInsnNode>> coordinates) {}

    private CubeCornerPatch() {}

    static boolean apply(AtlasMappings names, AtlasPatch.Classes input, Map<String, AtlasPatch.Replacement> patches)
            throws IOException {
        String cube = names.type(MODEL + "$Cube");
        String vertex = names.type(MODEL + "$Vertex");
        String host = names.type(MODEL);
        byte[] cubeBytes = input.read(cube);
        byte[] vertexBytes = input.read(vertex);
        if (cubeBytes == null && vertexBytes == null) return displayList(names, input, patches);
        if (cubeBytes == null || vertexBytes == null || patches.containsKey(cube) || patches.containsKey(vertex)) return false;
        var cubeClass = new ClassNode();
        var vertexClass = new ClassNode();
        new ClassReader(cubeBytes).accept(cubeClass, 0);
        new ClassReader(vertexBytes).accept(vertexClass, 0);
        if (!cube.equals(cubeClass.name) || !vertex.equals(vertexClass.name)) return false;
        if (cubeClass.nestHostClass == null && vertexClass.nestHostClass == null) {
            byte[] original = input.read(host);
            if (original == null || patches.containsKey(host)) return false;
            var model = new ClassNode();
            new ClassReader(original).accept(model, 0);
            if (!host.equals(model.name) || !LegacyCubeCornerPatch.apply(names, model, cubeClass, vertexClass)) return false;
            patches.putAll(Map.of(host, new AtlasPatch.Replacement(original, write(model)),
                    cube, new AtlasPatch.Replacement(cubeBytes, write(cubeClass)),
                    vertex, new AtlasPatch.Replacement(vertexBytes, write(vertexClass))));
            return true;
        }
        if (!host.equals(cubeClass.nestHostClass) || !host.equals(vertexClass.nestHostClass)) return false;

        var constructors = new ArrayList<MethodNode>();
        var cornerStores = new ArrayList<List<VarInsnNode>>();
        Site site = null;
        for (MethodNode method : cubeClass.methods) {
            if ("<init>".equals(method.name)) {
                List<VarInsnNode> stores = corners(method, vertex);
                if (stores.size() == 8) {
                    constructors.add(method);
                    cornerStores.add(stores);
                }
            } else if ("compile".equals(names.member(cube, method.name, method.desc))) {
                Site found = locate(names, method, vertex);
                if (found != null) {
                    if (site != null) return false;
                    site = found;
                }
            }
        }
        MethodNode remap = remap(names, vertexClass);
        if (site == null || remap == null || constructors.isEmpty()) return false;

        CornerTable table = cornerTable(site);
        if (table != null && !immutableCoordinates(table, vertexClass)) table = null;
        if (table != null) {
            for (int i = 0; i < constructors.size(); i++) {
                if (!cuboidLayout(constructors.get(i), cornerStores.get(i))) {
                    table = null;
                    break;
                }
            }
        }
        if (table != null) {
            cubeClass.fields.add(new FieldNode(ACC_PRIVATE | ACC_SYNTHETIC, CORNERS, "[F", null, null));
            cubeClass.methods.add(prepare(cube, table));
        }
        tagVertex(vertexClass, remap, ACC_PRIVATE);
        for (int i = 0; i < constructors.size(); i++) {
            var constructor = constructors.get(i);
            var stores = cornerStores.get(i);
            tagCorners(constructor, stores, vertex);
            if (table != null) packCoordinates(constructor, stores, cube, table);
        }
        reuse(site, cube, vertex, names.type(BUFFER_BUILDER), table);

        byte[] compiled = write(cubeClass);
        byte[] tagged = write(vertexClass);
        patches.put(cube, new AtlasPatch.Replacement(cubeBytes, compiled));
        patches.put(vertex, new AtlasPatch.Replacement(vertexBytes, tagged));
        return true;
    }

    private static boolean displayList(AtlasMappings names, AtlasPatch.Classes input, Map<String, AtlasPatch.Replacement> patches)
            throws IOException {
        var originals = new ArrayList<byte[]>();
        var types = new ArrayList<ClassNode>();
        for (String symbol : List.of(DisplayListCubePatch.CUBE, DisplayListCubePatch.FACE, DisplayListCubePatch.VERTEX)) {
            String owner = names.type(symbol);
            byte[] original = input.read(owner);
            if (original == null || patches.containsKey(owner)) return false;
            var node = new ClassNode();
            new ClassReader(original).accept(node, 0);
            if (!owner.equals(node.name)) return false;
            originals.add(original);
            types.add(node);
        }
        if (!DisplayListCubePatch.apply(names, types.get(0), types.get(1), types.get(2))) return false;
        Map<String, AtlasPatch.Replacement> replacements = new java.util.HashMap<>();
        for (int i = 0; i < types.size(); i++) {
            ClassNode type = types.get(i);
            replacements.put(type.name, new AtlasPatch.Replacement(originals.get(i), write(type)));
        }
        patches.putAll(replacements);
        return true;
    }

    private static Site locate(AtlasMappings names, MethodNode method, String vertex) {
        String consumer = names.type(VERTEX_CONSUMER);
        Type[] arguments = Type.getArgumentTypes(method.desc);
        if (arguments.length < 2 || !arguments[0].equals(Type.getObjectType(names.type(POSE)))
                || !arguments[1].equals(Type.getObjectType(consumer)) || !method.tryCatchBlocks.isEmpty()) return null;
        List<AbstractInsnNode> code = code(method);
        if (code.isEmpty() || code.get(code.size() - 1).getOpcode() != RETURN
                || code.stream().filter(op -> op.getOpcode() == RETURN).count() != 1) return null;
        Site site = null;
        for (int i = 1; i + 1 < code.size(); i++) {
            if (!(code.get(i) instanceof VarInsnNode store) || store.getOpcode() != ASTORE || code.get(i - 1).getOpcode() != AALOAD) continue;
            int start = i + 1;
            int transform = positionLoads(names, code, start, vertex, store.var);
            if (transform < 0) continue;
            for (int emit = transform + 1; emit + 7 < code.size(); emit++) {
                if (code.get(emit) instanceof JumpInsnNode || code.get(emit) instanceof IincInsnNode
                        || code.get(emit).getOpcode() == RETURN) break;
                if (!load(code.get(emit), 2, ALOAD) || !(code.get(emit + 1) instanceof VarInsnNode point)
                        || point.getOpcode() != ALOAD || !(code.get(emit + 2) instanceof MethodInsnNode getter)
                        || !"()F".equals(getter.desc)) continue;
                String vector = getter.owner;
                if (!positionOutput(code, emit, point.var, vector, consumer)) continue;
                VarInsnNode destination = destination(code, transform, emit, point.var, vector, names);
                if (destination == INVALID_DESTINATION || site != null) return null;
                site = new Site(method, code.get(start), code.get(emit), store.var, point.var, vector, destination);
                break;
            }
        }
        return site;
    }

    private static int positionLoads(AtlasMappings names, List<AbstractInsnNode> code, int at, String vertex, int slot) {
        for (String axis : List.of("worldX", "worldY", "worldZ")) {
            if (at + 5 >= code.size() || !load(code.get(at++), slot, ALOAD)) return -1;
            AbstractInsnNode read = code.get(at++);
            if (read instanceof FieldInsnNode field && field.getOpcode() == GETFIELD && field.owner.equals(vertex)
                    && code.get(at++) instanceof MethodInsnNode getter && "()F".equals(getter.desc)
                    && code.get(at++) instanceof LdcInsnNode units && Float.valueOf(16).equals(units.cst)
                    && code.get(at++).getOpcode() == FDIV) {
                // Older layouts read the source vector directly.
            } else if (!(read instanceof MethodInsnNode call) || !call.owner.equals(vertex) || !"()F".equals(call.desc)
                    || !axis.equals(names.member(vertex, call.name, call.desc))) return -1;
            if (code.get(at++).getOpcode() != FSTORE) return -1;
        }
        return at;
    }

    private static boolean positionOutput(List<AbstractInsnNode> code, int emit, int result, String vector, String consumer) {
        for (int axis = 0; axis < 3; axis++) {
            int at = emit + 1 + axis * 2;
            if (!load(code.get(at), result, ALOAD) || !(code.get(at + 1) instanceof MethodInsnNode getter)
                    || !vector.equals(getter.owner) || !"()F".equals(getter.desc)) return false;
        }
        for (int i = emit + 7; i < code.size(); i++) {
            AbstractInsnNode op = code.get(i);
            if (op instanceof JumpInsnNode || op instanceof IincInsnNode || op.getOpcode() == RETURN) return false;
            if (op instanceof MethodInsnNode sink) return sink.getOpcode() == INVOKEINTERFACE && sink.owner.equals(consumer)
                    && ("(FFFIFFIIFFF)V".equals(sink.desc) || "(FFFFFFFFFIIFFF)V".equals(sink.desc));
        }
        return false;
    }

    private static final VarInsnNode INVALID_DESTINATION = new VarInsnNode(ALOAD, -1);

    private static VarInsnNode destination(List<AbstractInsnNode> code, int from, int emit, int result, String vector,
            AtlasMappings names) {
        if (VECTOR3.equals(vector) && emit >= from + 6
                && load(code.get(emit - 1), result, ASTORE) && code.get(emit - 3) instanceof VarInsnNode dest
                && dest.getOpcode() == ALOAD && code.get(emit - 2) instanceof MethodInsnNode call
                && call.owner.equals("org/joml/Matrix4f") && call.name.equals("transformPosition")
                && call.desc.equals("(FFFLorg/joml/Vector3f;)Lorg/joml/Vector3f;")) return dest;
        if (("org/joml/Vector4f".equals(vector) || names.type("com/mojang/math/Vector4f").equals(vector))
                && code.subList(from, emit).stream().anyMatch(op -> op instanceof TypeInsnNode create
                        && create.getOpcode() == NEW && create.desc.equals(vector))
                && code.subList(from, emit).stream().anyMatch(op -> load(op, result, ASTORE))) return null;
        return INVALID_DESTINATION;
    }

    private static CornerTable cornerTable(Site site) {
        if (site.destination == null) return null;
        List<AbstractInsnNode> instructions = code(site.compile);
        int start = instructions.indexOf(site.start);
        int destination = instructions.indexOf(site.destination);
        List<List<AbstractInsnNode>> coordinates = new ArrayList<>();
        int cursor = start;
        for (int axis = 0; axis < 3; axis++) {
            int end = cursor;
            while (end < destination && instructions.get(end).getOpcode() != FSTORE) end++;
            if (end == destination) return null;
            coordinates.add(instructions.subList(cursor + 1, end));
            cursor = end + 1;
        }
        // The older, mutable vector layout continues to use the original point transform.
        if (coordinates.stream().anyMatch(component -> component.size() != 1)) return null;
        if (destination - cursor != 4 || !(instructions.get(cursor) instanceof VarInsnNode load)
                || load.getOpcode() != ALOAD || instructions.size() < 12
                || !(instructions.get(1) instanceof MethodInsnNode pose)
                || !pose.desc.equals("()L" + MATRIX4 + ";")
                || !(instructions.get(2) instanceof VarInsnNode matrix) || matrix.getOpcode() != ASTORE
                || matrix.var != load.var || !(instructions.get(8) instanceof FieldInsnNode polygons)
                || polygons.getOpcode() != GETFIELD || !polygons.desc.startsWith("[L")) return null;
        return new CornerTable(matrix, polygons, coordinates);
    }

    private static boolean cuboidLayout(MethodNode constructor, List<VarInsnNode> stores) {
        List<AbstractInsnNode> code = code(constructor);
        int[][] coordinates = new int[8][3];
        for (int corner = 0; corner < 8; corner++) {
            int start = code.indexOf(stores.get(corner)) - 6;
            for (int axis = 0; axis < 3; axis++) {
                if (!(code.get(start + axis) instanceof VarInsnNode coordinate) || coordinate.getOpcode() != FLOAD) return false;
                coordinates[corner][axis] = coordinate.var;
            }
        }
        for (int corner = 0; corner < 8; corner++) {
            for (int axis = 0; axis < 3; axis++) {
                int endpoint = (CORNER_AXES[corner] & (1 << axis)) == 0 ? 0 : AXIS_ENDPOINT[axis];
                if (coordinates[corner][axis] != coordinates[endpoint][axis]) return false;
            }
        }
        return true;
    }

    private static boolean immutableCoordinates(CornerTable table, ClassNode vertex) {
        for (var component : table.coordinates) {
            if (!(component.get(0) instanceof MethodInsnNode read) || !read.owner.equals(vertex.name)) return false;
            MethodNode getter = vertex.methods.stream().filter(m -> m.name.equals(read.name) && m.desc.equals("()F"))
                    .findFirst().orElse(null);
            if (getter == null) return false;
            List<AbstractInsnNode> code = code(getter);
            if (code.size() != 5 || !load(code.get(0), 0, ALOAD)
                    || !(code.get(1) instanceof FieldInsnNode field) || field.getOpcode() != GETFIELD
                    || !field.owner.equals(vertex.name) || !field.desc.equals("F")
                    || !(code.get(2) instanceof LdcInsnNode scale) || !Float.valueOf(16).equals(scale.cst)
                    || code.get(3).getOpcode() != FDIV || code.get(4).getOpcode() != FRETURN
                    || vertex.fields.stream().noneMatch(f -> f.name.equals(field.name) && (f.access & ACC_FINAL) != 0)) return false;
        }
        return true;
    }

    private static void packCoordinates(MethodNode constructor, List<VarInsnNode> stores, String cube, CornerTable table) {
        for (int corner = 0; corner < stores.size(); corner++) {
            var store = stores.get(corner);
            var save = new InsnList();
            if (corner == 0) {
                save.add(new VarInsnNode(ALOAD, 0));
                save.add(new IntInsnNode(BIPUSH, 6));
                save.add(new IntInsnNode(NEWARRAY, T_FLOAT));
                save.add(new FieldInsnNode(PUTFIELD, cube, CORNERS, "[F"));
            }
            for (int axis = 0; axis < 3; axis++) {
                if (corner != 0 && corner != AXIS_ENDPOINT[axis]) continue;
                save.add(new VarInsnNode(ALOAD, 0));
                save.add(new FieldInsnNode(GETFIELD, cube, CORNERS, "[F"));
                save.add(new IntInsnNode(BIPUSH, 2 * axis + (corner == 0 ? 0 : 1)));
                save.add(new VarInsnNode(ALOAD, store.var));
                save.add(table.coordinates.get(axis).get(0).clone(Map.of()));
                save.add(new InsnNode(FASTORE));
            }
            constructor.instructions.insert(store, save);
        }
    }

    private static String prepareDescriptor() {
        return "(L" + MATRIX4 + ";L" + SCRATCH + ";)V";
    }

    private static MethodNode prepare(String cube, CornerTable table) {
        var out = new MethodNode(ACC_PRIVATE | ACC_SYNTHETIC, PREPARE, prepareDescriptor(), null, null);
        var exit = new LabelNode();
        var loop = new LabelNode();
        var initialized = new LabelNode();
        var initializeLater = new LabelNode();
        out.visitVarInsn(ALOAD, 2);
        out.instructions.add(new JumpInsnNode(IFNULL, exit));
        out.visitVarInsn(ALOAD, 0);
        out.visitFieldInsn(GETFIELD, cube, CORNERS, "[F");
        out.visitVarInsn(ASTORE, 3);
        out.visitVarInsn(ALOAD, 3);
        out.instructions.add(new JumpInsnNode(IFNULL, exit));
        out.visitVarInsn(ALOAD, 0);
        out.instructions.add(table.polygons.clone(Map.of()));
        out.visitInsn(ARRAYLENGTH);
        out.visitInsn(ICONST_3);
        out.instructions.add(new JumpInsnNode(IF_ICMPLT, exit));
        out.visitVarInsn(ALOAD, 1);
        out.visitMethodInsn(INVOKEVIRTUAL, "java/lang/Object", "getClass", "()Ljava/lang/Class;", false);
        out.visitLdcInsn(Type.getObjectType(MATRIX4));
        out.instructions.add(new JumpInsnNode(IF_ACMPNE, exit));
        out.visitVarInsn(ALOAD, 1);
        out.visitMethodInsn(INVOKEVIRTUAL, MATRIX4, "properties", "()I", false);
        // JOML has distinct identity and translation transforms with different rounding.
        out.visitIntInsn(BIPUSH, 4 | 8);
        out.visitInsn(IAND);
        out.instructions.add(new JumpInsnNode(IFNE, exit));

        out.visitVarInsn(ALOAD, 2);
        out.visitFieldInsn(GETFIELD, SCRATCH, "packedCornersInitialized", "Z");
        out.instructions.add(new JumpInsnNode(IFNE, initialized));
        out.visitInsn(ICONST_0);
        out.visitVarInsn(ISTORE, 4);
        out.instructions.add(loop);
        out.visitVarInsn(ILOAD, 4);
        out.visitIntInsn(BIPUSH, 8);
        out.instructions.add(new JumpInsnNode(IF_ICMPGE, initializeLater));
        arrayIndex(out.instructions, 2, 4);
        out.visitTypeInsn(NEW, VECTOR3);
        out.visitInsn(DUP);
        out.visitMethodInsn(INVOKESPECIAL, VECTOR3, "<init>", "()V", false);
        out.visitInsn(AASTORE);
        out.visitIincInsn(4, 1);
        out.instructions.add(new JumpInsnNode(GOTO, loop));
        out.instructions.add(initializeLater);
        out.visitVarInsn(ALOAD, 2);
        out.visitInsn(ICONST_1);
        out.visitFieldInsn(PUTFIELD, SCRATCH, "packedCornersInitialized", "Z");
        out.instructions.add(initialized);
        for (int component = 0; component < 6; component++) {
            out.visitVarInsn(ALOAD, 3);
            out.visitIntInsn(BIPUSH, component);
            out.visitInsn(FALOAD);
            out.visitVarInsn(FSTORE, 5 + component);
        }
        for (int corner = 0; corner < 8; corner++) {
            out.visitVarInsn(ALOAD, 2);
            out.visitFieldInsn(GETFIELD, SCRATCH, "positions", "[Ljava/lang/Object;");
            out.visitIntInsn(BIPUSH, corner);
            out.visitInsn(AALOAD);
            out.visitTypeInsn(CHECKCAST, VECTOR3);
            out.visitVarInsn(ASTORE, 21 + corner);
        }
        for (int axis = 0; axis < 3; axis++) prepareAxis(out, axis);
        out.visitVarInsn(ALOAD, 2);
        out.visitIntInsn(SIPUSH, 255);
        out.visitFieldInsn(PUTFIELD, SCRATCH, "valid", "I");
        out.instructions.add(exit);
        out.visitInsn(RETURN);
        return out;
    }

    private static void prepareAxis(MethodNode out, int axis) {
        // Share the Z terms and then the YZ sums without changing JOML's FMA order.
        for (int term = 0; term < 4; term++) {
            out.visitVarInsn(ALOAD, 1);
            out.visitMethodInsn(INVOKEVIRTUAL, MATRIX4, "m" + term + axis, "()F", false);
            out.visitVarInsn(FSTORE, 11 + term);
        }
        for (int side = 0; side < 2; side++) {
            fma(out, 13, 9 + side, 14);
            out.visitVarInsn(FSTORE, 15 + side);
        }
        for (int plane = 0; plane < 4; plane++) {
            fma(out, 12, 7 + (plane & 1), 15 + (plane >> 1));
            out.visitVarInsn(FSTORE, 17 + plane);
        }
        for (int corner = 0; corner < 8; corner++) {
            int bits = CORNER_AXES[corner];
            out.visitVarInsn(ALOAD, 21 + corner);
            fma(out, 11, 5 + (bits & 1), 17 + (bits >> 1));
            out.visitFieldInsn(PUTFIELD, VECTOR3, "xyz".substring(axis, axis + 1), "F");
        }
    }

    private static void fma(MethodNode out, int scale, int position, int offset) {
        out.visitVarInsn(FLOAD, scale);
        out.visitVarInsn(FLOAD, position);
        out.visitVarInsn(FLOAD, offset);
        out.visitMethodInsn(INVOKESTATIC, "org/joml/Math", "fma", "(FFF)F", false);
    }

    private static void reuse(Site site, String cube, String vertex, String builder, CornerTable table) {
        MethodNode method = site.compile;
        Scope scope = new Scope(method);
        if (table != null) {
            var precompute = new InsnList();
            var fallback = new LabelNode();
            precompute.add(new VarInsnNode(ALOAD, 2));
            precompute.add(new TypeInsnNode(INSTANCEOF, builder));
            precompute.add(new JumpInsnNode(IFEQ, fallback));
            precompute.add(new VarInsnNode(ALOAD, 2));
            precompute.add(new MethodInsnNode(INVOKEVIRTUAL, "java/lang/Object", "getClass", "()Ljava/lang/Class;", false));
            precompute.add(new LdcInsnNode(Type.getObjectType(builder)));
            precompute.add(new JumpInsnNode(IF_ACMPNE, fallback));
            precompute.add(new VarInsnNode(ALOAD, 0));
            precompute.add(new VarInsnNode(ALOAD, table.matrix.var));
            precompute.add(new VarInsnNode(ALOAD, scope.scratch));
            precompute.add(new MethodInsnNode(INVOKEVIRTUAL, cube, PREPARE, prepareDescriptor(), false));
            precompute.add(fallback);
            method.instructions.insert(table.matrix, precompute);
        }

        scope.reuse(0, site.vertex, site.result, vertex, site.vector, site.start, site.emit);
        if (site.destination != null) reuseDestination(site, scope.scratch, scope.index);
        scope.close();
    }

    private static void reuseDestination(Site site, int scratch, int index) {
        var original = new LabelNode();
        var ready = new LabelNode();
        var destination = new InsnList();
        destination.add(new VarInsnNode(ILOAD, index));
        destination.add(new JumpInsnNode(IFLT, original));
        arrayIndex(destination, scratch, index);
        destination.add(new InsnNode(AALOAD));
        destination.add(new TypeInsnNode(CHECKCAST, VECTOR3));
        destination.add(new InsnNode(DUP));
        destination.add(new JumpInsnNode(IFNONNULL, ready));
        destination.add(new InsnNode(POP));
        destination.add(new TypeInsnNode(NEW, VECTOR3));
        destination.add(new InsnNode(DUP));
        destination.add(new MethodInsnNode(INVOKESPECIAL, VECTOR3, "<init>", "()V", false));
        destination.add(new JumpInsnNode(GOTO, ready));
        destination.add(original);
        destination.add(new VarInsnNode(ALOAD, site.destination.var));
        destination.add(ready);
        site.compile.instructions.insertBefore(site.destination, destination);
        site.compile.instructions.remove(site.destination);
    }

    private static byte[] write(ClassNode node) {
        var writer = new ClassWriter(ClassWriter.COMPUTE_FRAMES);
        node.accept(writer);
        return writer.toByteArray();
    }

}
