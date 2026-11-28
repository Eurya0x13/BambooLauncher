package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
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
    private static final String MODEL = "net/minecraft/client/model/geom/ModelPart";
    private static final String SCRATCH = "dev/bamboo/terrain/CubeCornerScratch";
    private static final String OWNER = "bamboo$cornerOwner";
    private static final String CORNER = "bamboo$cornerIndex";
    private static final String CORNERS = "bamboo$cubeCorners";
    private static final String PREPARE = "bamboo$prepareCubeCorners";
    private static final String OBJECT = "Ljava/lang/Object;";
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
        if (cubeBytes == null || vertexBytes == null || patches.containsKey(cube) || patches.containsKey(vertex)) return false;
        var cubeClass = new ClassNode();
        var vertexClass = new ClassNode();
        new ClassReader(cubeBytes).accept(cubeClass, 0);
        new ClassReader(vertexBytes).accept(vertexClass, 0);
        if (!cube.equals(cubeClass.name) || !vertex.equals(vertexClass.name) || !host.equals(cubeClass.nestHostClass)
                || !host.equals(vertexClass.nestHostClass)
                || vertexClass.fields.stream().anyMatch(field -> OWNER.equals(field.name) || CORNER.equals(field.name))) return false;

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
        MethodNode remap = vertexClass.methods.stream().filter(method -> method.desc.equals("(FF)L" + vertex + ";")
                && "remap".equals(names.member(vertex, method.name, method.desc))
                && copiesPosition(method, vertexClass)).findFirst().orElse(null);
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
        vertexClass.fields.add(new FieldNode(ACC_PRIVATE | ACC_SYNTHETIC, OWNER, OBJECT, null, null));
        vertexClass.fields.add(new FieldNode(ACC_PRIVATE | ACC_SYNTHETIC, CORNER, "I", null, null));
        propagateTag(remap, vertex);
        for (int ctor = 0; ctor < constructors.size(); ctor++) {
            assignCorners(constructors.get(ctor), cornerStores.get(ctor), cube, vertex, table);
        }
        reuse(site, cube, vertex, names.type(BUFFER_BUILDER), table);

        byte[] compiled = write(cubeClass);
        byte[] tagged = write(vertexClass);
        patches.put(cube, new AtlasPatch.Replacement(cubeBytes, compiled));
        patches.put(vertex, new AtlasPatch.Replacement(vertexBytes, tagged));
        return true;
    }

    private static List<VarInsnNode> corners(MethodNode constructor, String vertex) {
        List<AbstractInsnNode> code = code(constructor);
        var stores = new ArrayList<VarInsnNode>();
        for (int i = 7; i + 1 < code.size(); i++) {
            if (!(code.get(i) instanceof MethodInsnNode call) || call.getOpcode() != INVOKESPECIAL
                    || !vertex.equals(call.owner) || !"<init>".equals(call.name)) continue;
            if (!"(FFFFF)V".equals(call.desc) || !(code.get(i - 7) instanceof TypeInsnNode allocation)
                    || allocation.getOpcode() != NEW || !allocation.desc.equals(vertex) || code.get(i - 6).getOpcode() != DUP
                    || !(code.get(i + 1) instanceof VarInsnNode store) || store.getOpcode() != ASTORE) return List.of();
            if (code.subList(i - 5, i).stream().anyMatch(op -> op.getOpcode() != FLOAD && op.getOpcode() != FCONST_0
                    && op.getOpcode() != FCONST_1 && op.getOpcode() != FCONST_2
                    && !(op instanceof LdcInsnNode constant && constant.cst instanceof Float))) return List.of();
            stores.add(store);
        }
        return stores;
    }

    private static boolean copiesPosition(MethodNode method, ClassNode vertex) {
        List<AbstractInsnNode> code = code(method);
        if (code.size() != 8 && code.size() != 12) return false;
        if (!(code.get(0) instanceof TypeInsnNode create) || create.getOpcode() != NEW || !vertex.name.equals(create.desc)
                || code.get(1).getOpcode() != DUP || !method.tryCatchBlocks.isEmpty()) return false;
        int end = code.size() - 4;
        StringBuilder descriptor = new StringBuilder("(");
        var position = new ArrayList<FieldInsnNode>();
        for (int i = 2; i < end; i += 2) {
            if (!load(code.get(i), 0, ALOAD) || !(code.get(i + 1) instanceof FieldInsnNode field)
                    || field.getOpcode() != GETFIELD || !field.owner.equals(vertex.name)) return false;
            if (field.desc.equals("F") != (code.size() == 12)) return false;
            position.add(field);
            descriptor.append(field.desc);
        }
        return load(code.get(end), 1, FLOAD) && load(code.get(end + 1), 2, FLOAD)
                && code.get(end + 2) instanceof MethodInsnNode init && init.getOpcode() == INVOKESPECIAL
                && init.owner.equals(vertex.name) && "<init>".equals(init.name)
                && init.desc.equals(descriptor.append("FF)V").toString()) && code.get(end + 3).getOpcode() == ARETURN
                && vertex.methods.stream().anyMatch(ctor -> ctor.name.equals(init.name) && ctor.desc.equals(init.desc)
                        && assignsPosition(ctor, vertex, position));
    }

    private static boolean assignsPosition(MethodNode ctor, ClassNode vertex, List<FieldInsnNode> fields) {
        List<AbstractInsnNode> instructions = code(ctor);
        if (instructions.size() != 3 * (fields.size() + 2) + 3 || !ctor.tryCatchBlocks.isEmpty()
                || !load(instructions.get(0), 0, ALOAD)
                || !(instructions.get(1) instanceof MethodInsnNode init) || init.getOpcode() != INVOKESPECIAL
                || !init.owner.equals(vertex.superName) || !"<init>".equals(init.name) || !"()V".equals(init.desc)
                || instructions.get(instructions.size() - 1).getOpcode() != RETURN) return false;
        Type[] args = Type.getArgumentTypes(ctor.desc);
        for (int i = 0; i < args.length; i++) {
            int at = 2 + i * 3;
            if (!load(instructions.get(at), 0, ALOAD) || !load(instructions.get(at + 1), 1 + i, args[i].getOpcode(ILOAD))
                    || !(instructions.get(at + 2) instanceof FieldInsnNode store) || store.getOpcode() != PUTFIELD
                    || !store.owner.equals(vertex.name) || !store.desc.equals(args[i].getDescriptor())) return false;
            if (i < fields.size() && !store.name.equals(fields.get(i).name)) return false;
            if (i >= fields.size() && fields.stream().anyMatch(field -> field.name.equals(store.name))) return false;
        }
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

    private static void assignCorners(MethodNode constructor, List<VarInsnNode> stores, String cube, String vertex, CornerTable table) {
        for (int corner = 0; corner < stores.size(); corner++) {
            var store = stores.get(corner);
            var tag = new InsnList();
            tag.add(new VarInsnNode(ALOAD, store.var));
            tag.add(new VarInsnNode(ALOAD, 0));
            tag.add(new FieldInsnNode(PUTFIELD, vertex, OWNER, OBJECT));
            tag.add(new VarInsnNode(ALOAD, store.var));
            tag.add(new IntInsnNode(BIPUSH, corner));
            tag.add(new FieldInsnNode(PUTFIELD, vertex, CORNER, "I"));
            if (table != null) {
                if (corner == 0) {
                    tag.add(new VarInsnNode(ALOAD, 0));
                    tag.add(new IntInsnNode(BIPUSH, 6));
                    tag.add(new IntInsnNode(NEWARRAY, T_FLOAT));
                    tag.add(new FieldInsnNode(PUTFIELD, cube, CORNERS, "[F"));
                }
                for (int axis = 0; axis < 3; axis++) {
                    if (corner != 0 && corner != AXIS_ENDPOINT[axis]) continue;
                    tag.add(new VarInsnNode(ALOAD, 0));
                    tag.add(new FieldInsnNode(GETFIELD, cube, CORNERS, "[F"));
                    tag.add(new IntInsnNode(BIPUSH, 2 * axis + (corner == 0 ? 0 : 1)));
                    tag.add(new VarInsnNode(ALOAD, store.var));
                    tag.add(table.coordinates.get(axis).get(0).clone(Map.of()));
                    tag.add(new InsnNode(FASTORE));
                }
            }
            constructor.instructions.insert(store, tag);
        }
    }

    private static void propagateTag(MethodNode remap, String vertex) {
        var tag = new InsnList();
        for (String field : List.of(OWNER, CORNER)) {
            String desc = field.equals(OWNER) ? OBJECT : "I";
            tag.add(new InsnNode(DUP));
            tag.add(new VarInsnNode(ALOAD, 0));
            tag.add(new FieldInsnNode(GETFIELD, vertex, field, desc));
            tag.add(new FieldInsnNode(PUTFIELD, vertex, field, desc));
        }
        List<AbstractInsnNode> instructions = code(remap);
        remap.instructions.insertBefore(instructions.get(instructions.size() - 1), tag);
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
        int scratch = method.maxLocals++;
        int index = method.maxLocals++;
        int failure = method.maxLocals++;
        var start = new LabelNode();
        var end = new LabelNode();
        var handler = new LabelNode();
        var setup = new InsnList();
        setup.add(new MethodInsnNode(INVOKESTATIC, SCRATCH, "acquire", "()L" + SCRATCH + ";", false));
        setup.add(new VarInsnNode(ASTORE, scratch));
        setup.add(start);
        method.instructions.insert(setup);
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
            precompute.add(new VarInsnNode(ALOAD, scratch));
            precompute.add(new MethodInsnNode(INVOKEVIRTUAL, cube, PREPARE, prepareDescriptor(), false));
            precompute.add(fallback);
            method.instructions.insert(table.matrix, precompute);
        }

        var compute = new LabelNode();
        var emit = new LabelNode();
        var choose = new InsnList();
        choose.add(new InsnNode(ICONST_M1));
        choose.add(new VarInsnNode(ISTORE, index));
        choose.add(new VarInsnNode(ALOAD, scratch));
        choose.add(new JumpInsnNode(IFNULL, compute));
        choose.add(new VarInsnNode(ALOAD, site.vertex));
        choose.add(new FieldInsnNode(GETFIELD, vertex, OWNER, OBJECT));
        choose.add(new VarInsnNode(ALOAD, 0));
        choose.add(new JumpInsnNode(IF_ACMPNE, compute));
        choose.add(new VarInsnNode(ALOAD, site.vertex));
        choose.add(new FieldInsnNode(GETFIELD, vertex, CORNER, "I"));
        choose.add(new VarInsnNode(ISTORE, index));
        choose.add(new VarInsnNode(ALOAD, scratch));
        choose.add(new FieldInsnNode(GETFIELD, SCRATCH, "valid", "I"));
        bit(choose, index);
        choose.add(new InsnNode(IAND));
        choose.add(new JumpInsnNode(IFEQ, compute));
        arrayIndex(choose, scratch, index);
        choose.add(new InsnNode(AALOAD));
        choose.add(new TypeInsnNode(CHECKCAST, site.vector));
        choose.add(new VarInsnNode(ASTORE, site.result));
        choose.add(new JumpInsnNode(GOTO, emit));
        choose.add(compute);
        method.instructions.insertBefore(site.start, choose);
        if (site.destination != null) reuseDestination(site, scratch, index);

        var store = new InsnList();
        store.add(new VarInsnNode(ILOAD, index));
        store.add(new JumpInsnNode(IFLT, emit));
        arrayIndex(store, scratch, index);
        store.add(new VarInsnNode(ALOAD, site.result));
        store.add(new InsnNode(AASTORE));
        store.add(new VarInsnNode(ALOAD, scratch));
        store.add(new InsnNode(DUP));
        store.add(new FieldInsnNode(GETFIELD, SCRATCH, "valid", "I"));
        bit(store, index);
        store.add(new InsnNode(IOR));
        store.add(new FieldInsnNode(PUTFIELD, SCRATCH, "valid", "I"));
        store.add(emit);
        method.instructions.insertBefore(site.emit, store);

        var finish = new InsnList();
        finish.add(end);
        release(finish, scratch);
        List<AbstractInsnNode> instructions = code(method);
        method.instructions.insertBefore(instructions.get(instructions.size() - 1), finish);
        var exceptional = new InsnList();
        exceptional.add(handler);
        exceptional.add(new VarInsnNode(ASTORE, failure));
        release(exceptional, scratch);
        exceptional.add(new VarInsnNode(ALOAD, failure));
        exceptional.add(new InsnNode(ATHROW));
        method.instructions.add(exceptional);
        method.tryCatchBlocks.add(new TryCatchBlockNode(start, end, handler, null));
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

    private static void arrayIndex(InsnList code, int scratch, int index) {
        code.add(new VarInsnNode(ALOAD, scratch));
        code.add(new FieldInsnNode(GETFIELD, SCRATCH, "positions", "[Ljava/lang/Object;"));
        code.add(new VarInsnNode(ILOAD, index));
    }

    private static void bit(InsnList code, int index) {
        code.add(new InsnNode(ICONST_1));
        code.add(new VarInsnNode(ILOAD, index));
        code.add(new InsnNode(ISHL));
    }

    private static void release(InsnList code, int scratch) {
        code.add(new VarInsnNode(ALOAD, scratch));
        code.add(new MethodInsnNode(INVOKESTATIC, SCRATCH, "release", "(L" + SCRATCH + ";)V", false));
    }

    private static byte[] write(ClassNode node) {
        var writer = new ClassWriter(ClassWriter.COMPUTE_FRAMES);
        node.accept(writer);
        return writer.toByteArray();
    }

    private static boolean load(AbstractInsnNode op, int slot, int opcode) {
        return op instanceof VarInsnNode variable && variable.var == slot && variable.getOpcode() == opcode;
    }

    private static List<AbstractInsnNode> code(MethodNode method) {
        return Arrays.stream(method.instructions.toArray()).filter(op -> op.getOpcode() >= 0).toList();
    }
}
