package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import java.io.IOException;
import java.lang.reflect.Array;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.zip.ZipFile;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/** Replays the client cube and face methods against a recording vertex sink. */
public final class LegacyCubeVerticesTest {
    private static final String TEST = Type.getInternalName(LegacyCubeVerticesTest.class);
    private static List<String> output;
    private static int cachedCoordinates;

    public static void main(String[] args) throws Exception {
        if (args.length == 0 || args.length % 2 != 0) throw new IllegalArgumentException("Pass client and mapping pairs");
        for (int i = 0; i < args.length; i += 2) {
            Path path = Path.of(args[i]);
            AtlasMappings names = TerrainFacingLayoutTest.mappings(path, args[i + 1]);
            try (ZipFile client = new ZipFile(path.toFile())) {
                AtlasPatch.Classes classes = name -> read(client, name);
                Map<String, AtlasPatch.Replacement> patches = new HashMap<>();
                check(CubeCornerPatch.apply(names, classes, patches), "cube matcher rejected " + path);
                check(replay(names, classes, Map.of(), false).equals(replay(names, classes, patches, true)),
                        "cube output differs for " + path);
                System.out.println(path.getFileName() + ": matching vertices, UVs and normals");
            }
        }
    }

    private static List<String> replay(AtlasMappings names, AtlasPatch.Classes classes,
            Map<String, AtlasPatch.Replacement> patches, boolean patched) throws Exception {
        String cube = names.type(DisplayListCubePatch.CUBE);
        String face = names.type(DisplayListCubePatch.FACE);
        String vertex = names.type(DisplayListCubePatch.VERTEX);
        ClassNode cubeNode = new ClassNode();
        new ClassReader(classes.read(cube)).accept(cubeNode, 0);
        MethodNode draw = cubeNode.methods.stream().filter(method -> "compile".equals(
                names.member(cube, method.name, method.desc))).findFirst().orElseThrow();
        String sink = Type.getArgumentTypes(draw.desc)[0].getInternalName();
        String tessellator = names.type("com/mojang/blaze3d/vertex/Tesselator");

        ClassNode faceNode = new ClassNode();
        new ClassReader(patches.containsKey(face) ? patches.get(face).patched() : classes.read(face))
                .accept(faceNode, 0);
        for (MethodNode method : faceNode.methods) {
            for (AbstractInsnNode op : method.instructions) {
                if (op instanceof MethodInsnNode call && call.getOpcode() == INVOKESTATIC
                        && call.desc.equals("()L" + call.owner + ";")) tessellator = call.owner;
            }
        }
        addRecordingSink(faceNode, sink, tessellator);
        ClassWriter faceWriter = new ClassWriter(ClassWriter.COMPUTE_MAXS);
        faceNode.accept(faceWriter);

        MethodNode init = cubeNode.methods.stream().filter(method -> method.name.equals("<init>")
                && Type.getArgumentTypes(method.desc).length == 10).findFirst().orElseThrow();
        String holder = Type.getArgumentTypes(init.desc)[0].getInternalName();
        Map<String, String> fields = new HashMap<>();
        for (MethodNode method : cubeNode.methods) {
            if (!"<init>".equals(method.name)) continue;
            for (AbstractInsnNode op : method.instructions) {
                if (op instanceof FieldInsnNode field && field.owner.equals(holder)) {
                    fields.put(field.name, field.desc);
                }
            }
        }
        ClassWriter model = new ClassWriter(0);
        model.visit(V1_8, ACC_PUBLIC, holder, null, "java/lang/Object", null);
        for (var field : fields.entrySet()) model.visitField(ACC_PUBLIC, field.getKey(), field.getValue(), null, null);
        var ctor = model.visitMethod(ACC_PUBLIC, "<init>", "()V", null, null);
        ctor.visitCode();
        ctor.visitVarInsn(ALOAD, 0);
        ctor.visitMethodInsn(INVOKESPECIAL, "java/lang/Object", "<init>", "()V", false);
        ctor.visitInsn(RETURN);
        ctor.visitMaxs(1, 1);
        ctor.visitEnd();

        var loader = new ClassLoader(LegacyCubeVerticesTest.class.getClassLoader()) {
            @Override
            protected Class<?> findClass(String name) throws ClassNotFoundException {
                String internal = name.replace('.', '/');
                try {
                    byte[] bytes;
                    if (internal.equals(face)) bytes = faceWriter.toByteArray();
                    else if (internal.equals(holder)) bytes = model.toByteArray();
                    else if (patches.containsKey(internal)) bytes = patches.get(internal).patched();
                    else bytes = classes.read(internal);
                    if (bytes != null) return defineClass(name, bytes, 0, bytes.length);
                } catch (IOException failure) {
                    throw new ClassNotFoundException(name, failure);
                }
                throw new ClassNotFoundException(name);
            }
        };
        Class<?> modelClass = loader.loadClass(holder.replace('/', '.'));
        Class<?> cubeClass = loader.loadClass(cube.replace('/', '.'));
        Class<?> sinkClass = loader.loadClass(sink.replace('/', '.'));
        Class<?> vertexClass = loader.loadClass(vertex.replace('/', '.'));
        Class<?> vectorClass = loader.loadClass(names.type("net/minecraft/world/phys/Vec3").replace('/', '.'));
        Field pos = vertexClass.getField(names.runtimeMember(vertex, "pos",
                Type.getDescriptor(vectorClass)));
        Constructor<?> box = Arrays.stream(cubeClass.getConstructors())
                .filter(method -> method.getParameterCount() == 10).findFirst().orElseThrow();
        var compile = cubeClass.getMethod(draw.name, sinkClass, float.class);
        List<String> result = new ArrayList<>();
        for (boolean mirror : new boolean[] {false, true}) {
            Object part = modelClass.getConstructor().newInstance();
            for (Field field : modelClass.getFields()) {
                if (field.getType() == boolean.class) field.setBoolean(part, mirror);
                if (field.getType() == float.class) field.setFloat(part, 64);
                if (field.getType() == int.class) field.setInt(part, 64);
            }
            Object modelBox = box.newInstance(part, 5, 8, -1.2f, 4.0625f, -2.9f, 3, 5, 7, 0.104f);
            for (float scale : new float[] {0.0625f, 0.037f, -0.25f, -0.0f}) {
                result.addAll(draw(compile, modelBox, scale, patched ? 72 : 0));
            }
            if (!Modifier.isFinal(pos.getModifiers())) {
                Field faces = Arrays.stream(cubeClass.getDeclaredFields()).filter(field -> field.getType().isArray()
                        && field.getType().getComponentType().getName().equals(face.replace('/', '.')))
                        .findFirst().orElseThrow();
                faces.setAccessible(true);
                Object polygon = Array.get(faces.get(modelBox), 0);
                Field vertices = Arrays.stream(polygon.getClass().getFields()).filter(field -> field.getType().isArray()
                        && vertexClass.equals(field.getType().getComponentType())).findFirst().orElseThrow();
                Constructor<?> vector = vectorClass.getDeclaredConstructor(double.class, double.class, double.class);
                vector.setAccessible(true);
                pos.set(Array.get(vertices.get(polygon), 0), vector.newInstance(-0.375, 8.3, 12.1));
                result.addAll(draw(compile, modelBox, 0.037f, patched ? 69 : 0));
            }
        }
        int half = result.size() / 2;
        check(half > 0 && !result.subList(0, half).equals(result.subList(half, result.size())),
                "expected mirrored geometry to differ");
        return result;
    }

    private static List<String> draw(java.lang.reflect.Method compile, Object cube, float scale, int expected)
            throws Exception {
        output = new ArrayList<>();
        cachedCoordinates = 0;
        compile.invoke(cube, null, scale);
        check(cachedCoordinates == expected, "expected " + expected + " cached coordinates, got " + cachedCoordinates);
        check(!output.isEmpty(), "no vertex output");
        return output;
    }

    private static void addRecordingSink(ClassNode face, String sink, String tessellator) {
        for (MethodNode method : face.methods) {
            if (!"V".equals(Type.getReturnType(method.desc).getDescriptor())
                    || !method.desc.startsWith("(L" + sink + ";F")) continue;
            for (AbstractInsnNode op : method.instructions.toArray()) {
                if (op.getOpcode() == DALOAD) {
                    method.instructions.insert(op, new MethodInsnNode(INVOKESTATIC, TEST, "cached", "()V", false));
                } else if (op.getOpcode() == GETSTATIC && op instanceof FieldInsnNode field
                        && field.desc.startsWith("L")) {
                    method.instructions.set(op, new InsnNode(ACONST_NULL));
                } else if (op instanceof MethodInsnNode call
                        && (call.owner.equals(sink) || call.owner.equals(tessellator))) {
                    recordCall(method, call);
                }
            }
        }
    }

    private static void recordCall(MethodNode method, MethodInsnNode call) {
        InsnList replacement = new InsnList();
        Type[] args = Type.getArgumentTypes(call.desc);
        int[] locals = new int[args.length];
        for (int i = args.length - 1; i >= 0; i--) {
            locals[i] = method.maxLocals;
            method.maxLocals += args[i].getSize();
            replacement.add(new VarInsnNode(args[i].getOpcode(ISTORE), locals[i]));
        }
        if (call.getOpcode() != INVOKESTATIC) replacement.add(new InsnNode(POP));
        replacement.add(new LdcInsnNode(call.name + call.desc));
        replacement.add(new MethodInsnNode(INVOKESTATIC, TEST, "capture", "(Ljava/lang/String;)V", false));
        for (int i = 0; i < args.length; i++) {
            if (args[i].getSort() == Type.OBJECT) continue;
            replacement.add(new VarInsnNode(args[i].getOpcode(ILOAD), locals[i]));
            replacement.add(new MethodInsnNode(INVOKESTATIC, TEST, "capture", "(" + args[i].getDescriptor() + ")V", false));
        }
        Type result = Type.getReturnType(call.desc);
        if (result.getSort() == Type.OBJECT) replacement.add(new InsnNode(ACONST_NULL));
        else if (result.getSort() == Type.INT) replacement.add(new InsnNode(ICONST_0));
        else check(result.getSort() == Type.VOID, "unexpected vertex sink return " + result);
        method.instructions.insertBefore(call, replacement);
        method.instructions.remove(call);
    }

    public static void capture(String value) { output.add(value); }
    public static void capture(double value) { output.add(Long.toHexString(Double.doubleToRawLongBits(value))); }
    public static void capture(float value) { output.add(Integer.toHexString(Float.floatToRawIntBits(value))); }
    public static void capture(int value) { output.add(Integer.toString(value)); }
    public static void cached() { cachedCoordinates++; }

    private static byte[] read(ZipFile jar, String name) throws IOException {
        var entry = jar.getEntry(name + ".class");
        if (entry == null) return null;
        try (var input = jar.getInputStream(entry)) {
            return input.readAllBytes();
        }
    }

    private static void check(boolean passed, String message) {
        if (!passed) throw new AssertionError(message);
    }
}
