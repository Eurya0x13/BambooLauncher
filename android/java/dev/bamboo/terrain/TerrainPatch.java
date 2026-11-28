package dev.bamboo.terrain;

import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FieldInsnNode;
import org.objectweb.asm.tree.FieldNode;
import org.objectweb.asm.tree.FrameNode;
import org.objectweb.asm.tree.InsnList;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.tree.JumpInsnNode;
import org.objectweb.asm.tree.LabelNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.TryCatchBlockNode;
import org.objectweb.asm.tree.TypeInsnNode;
import org.objectweb.asm.tree.VarInsnNode;

import java.util.ArrayList;
import java.util.Arrays;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.DigestInputStream;
import java.security.MessageDigest;
import java.util.HexFormat;
import java.util.Set;

/** Version adapter for the signed 1.21.4 client. Short names come from Mojang's client mappings. */
final class TerrainPatch implements Opcodes {
    static final Set<String> CLASSES = Set.of("ffy", "gpn$b", "glv", "ffk", "glj");
    private static final String RENDERER = "dev/bamboo/terrain/TerrainRenderer";
    private static final String SHADER = "dev/bamboo/terrain/TerrainShader";
    private static final String BUFFER = RENDERER + "$SectionBuffer";
    private static final String MESH = "L" + RENDERER + "$Mesh;";
    private static final String SECTION = "Lgpn$b;";

    private TerrainPatch() {}

    static boolean supports(Path client) throws Exception {
        if (Files.size(client) != 28_335_587) return false;
        MessageDigest digest = MessageDigest.getInstance("SHA-256");
        try (InputStream input = new DigestInputStream(Files.newInputStream(client), digest)) {
            input.transferTo(OutputStream.nullOutputStream());
        }
        return HexFormat.of().formatHex(digest.digest())
                .equals("c17c450c6e72cc51297daa57ce38f800aa01cf022b743daa21a0512d326d894e");
    }

    static byte[] transform(String name, byte[] bytes) {
        ClassReader reader = new ClassReader(bytes);
        ClassNode tree = new ClassNode();
        reader.accept(tree, ClassReader.EXPAND_FRAMES);
        switch (name) {
            case "ffy" -> vertexBuffer(tree);
            case "gpn$b" -> renderSection(tree);
            case "glv" -> levelRenderer(tree);
            case "ffk" -> compiledShader(tree);
            case "glj" -> shaderProgram(tree);
            default -> throw new IllegalArgumentException(name);
        }
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        tree.accept(writer);
        return writer.toByteArray();
    }

    // VertexBuffer.upload/close. An accepted mesh replaces that buffer's per-section GPU upload.
    private static void vertexBuffer(ClassNode tree) {
        tree.interfaces.add(BUFFER);
        tree.fields.add(
                new FieldNode(ACC_PRIVATE | ACC_SYNTHETIC, "bambooSlice", MESH, null, null));
        tree.fields.add(new FieldNode(ACC_SYNTHETIC, "bambooSection", SECTION, null, null));

        MethodNode get =
                new MethodNode(ACC_PUBLIC | ACC_SYNTHETIC, "bambooMesh", "()" + MESH, null, null);
        get.instructions.add(code(load(0), get("ffy", "bambooSlice", MESH), op(ARETURN)));
        tree.methods.add(get);

        MethodNode set =
                new MethodNode(
                        ACC_PUBLIC | ACC_SYNTHETIC, "bambooMesh", "(" + MESH + ")V", null, null);
        set.instructions.add(code(load(0), load(1), put("ffy", "bambooSlice", MESH), op(RETURN)));
        tree.methods.add(set);

        MethodNode upload = method(tree, "a", "(Lffu;)V");
        LabelNode original = new LabelNode();
        upload.instructions.insert(
                code(
                        load(0),
                        get("ffy", "bambooSection", SECTION),
                        new JumpInsnNode(IFNULL, original),
                        load(0),
                        invoke("ffy", "e", "()Z"),
                        new JumpInsnNode(IFNE, original),
                        load(1),
                        invoke("ffu", "c", "()Lffu$a;"),
                        invoke("ffu$a", "a", "()Lfga;"),
                        new FieldInsnNode(GETSTATIC, "fft", "b", "Lfga;"),
                        new JumpInsnNode(IF_ACMPNE, original),
                        load(1),
                        invoke("ffu", "b", "()Ljava/nio/ByteBuffer;"),
                        new JumpInsnNode(IFNONNULL, original),
                        load(1),
                        invoke("ffu", "c", "()Lffu$a;"),
                        invoke("ffu$a", "d", "()Lfga$c;"),
                        new FieldInsnNode(GETSTATIC, "fga$c", "h", "Lfga$c;"),
                        new JumpInsnNode(IF_ACMPNE, original),
                        load(0),
                        load(1),
                        invoke("ffu", "a", "()Ljava/nio/ByteBuffer;"),
                        load(1),
                        invoke("ffu", "c", "()Lffu$a;"),
                        invoke("ffu$a", "b", "()I"),
                        load(0),
                        get("ffy", "bambooSection", SECTION),
                        invoke("gpn$b", "f", "()Lji;"),
                        op(DUP),
                        invoke("ji", "u", "()I"),
                        op(SWAP),
                        op(DUP),
                        invoke("ji", "v", "()I"),
                        op(SWAP),
                        invoke("ji", "w", "()I"),
                        call(RENDERER, "upload", "(L" + BUFFER + ";Ljava/nio/ByteBuffer;IIII)Z"),
                        new JumpInsnNode(IFEQ, original),
                        load(1),
                        invoke("ffu", "close", "()V"),
                        op(RETURN),
                        original,
                        frame("ffy", "ffu"),
                        load(0),
                        call(RENDERER, "release", "(L" + BUFFER + ";)V")));

        method(tree, "close", "()V")
                .instructions
                .insert(code(load(0), call(RENDERER, "release", "(L" + BUFFER + ";)V")));
    }

    // RenderSection owns exactly one buffer for each terrain layer.
    private static void renderSection(ClassNode tree) {
        MethodNode constructor = method(tree, "<init>", "(Lgpn;IJ)V");
        AbstractInsnNode end = one(constructor, i -> i.getOpcode() == RETURN);
        for (String layer : new String[] {"c", "d", "e"}) { // solid, cutout mipped, cutout
            constructor.instructions.insertBefore(
                    end,
                    code(
                            load(0),
                            get("gpn$b", "i", "Ljava/util/Map;"),
                            call("gmj", layer, "()Lgmj;"),
                            new MethodInsnNode(
                                    INVOKEINTERFACE,
                                    "java/util/Map",
                                    "get",
                                    "(Ljava/lang/Object;)Ljava/lang/Object;",
                                    true),
                            new TypeInsnNode(CHECKCAST, "ffy"),
                            load(0),
                            put("ffy", "bambooSection", SECTION)));
        }

        // A section object is recycled when the camera moves. Release its old placement promptly.
        MethodNode reposition = method(tree, "a", "(J)V");
        for (String layer : new String[] {"c", "d", "e"}) {
            reposition.instructions.insert(
                    code(
                            load(0),
                            call("gmj", layer, "()Lgmj;"),
                            invoke("gpn$b", "a", "(Lgmj;)Lffy;"),
                            call(RENDERER, "release", "(L" + BUFFER + ";)V")));
        }
    }

    // Keep vanilla layer setup, visibility order and shader uniforms. Route only the owned meshes
    // to region draws and flush while the original terrain shader and samplers are still bound.
    private static void levelRenderer(ClassNode tree) {
        MethodNode layer = method(tree, "a", "(Lgmj;DDDLorg/joml/Matrix4f;Lorg/joml/Matrix4f;)V");
        AbstractInsnNode uniform =
                one(
                        layer,
                        i -> i instanceof VarInsnNode v && v.getOpcode() == ASTORE && v.var == 14);
        LabelNode loop = nextLabel(uniform);
        FrameNode loopFrame = followingFrame(loop);
        ArrayList<Object> fallbackLocals = new ArrayList<>(loopFrame.local);
        fallbackLocals.add("gpn$b");
        fallbackLocals.add("ffy");

        layer.instructions.insert(
                uniform,
                code(
                        load(13),
                        load(13),
                        invoke("glj", "c", "()I"),
                        load(1),
                        new VarInsnNode(DLOAD, 2),
                        new VarInsnNode(DLOAD, 4),
                        new VarInsnNode(DLOAD, 6),
                        call(
                                RENDERER,
                                "beginLayer",
                                "(Ljava/lang/Object;ILjava/lang/Object;DDD)V")));
        AbstractInsnNode buffer =
                one(
                        layer,
                        i -> i instanceof VarInsnNode v && v.getOpcode() == ASTORE && v.var == 16);
        LabelNode vanilla = new LabelNode();
        layer.instructions.insert(
                buffer,
                code(
                        load(16),
                        call(RENDERER, "enqueue", "(L" + BUFFER + ";)Z"),
                        new JumpInsnNode(IFEQ, vanilla),
                        new JumpInsnNode(GOTO, loop),
                        vanilla,
                        frame(fallbackLocals.toArray())));

        AbstractInsnNode draw = one(layer, i -> calls(i, "ffy", "c", "()V"));
        layer.instructions.insert(draw, call(RENDERER, "vanillaDraw", "()V"));
        AbstractInsnNode clearShader = one(layer, i -> calls(i, "glj", "a", "()V"));
        layer.instructions.insertBefore(clearShader, call(RENDERER, "finishLayer", "()V"));
    }

    // Compile an augmented vertex shader with the game compiler. Driver failures can fall back to
    // the same shader source and render arena slices individually.
    private static void compiledShader(ClassNode tree) {
        String signature = "(Lakv;Lffk$a;Ljava/lang/String;)Lffk;";
        MethodNode original = method(tree, "a", signature);
        original.name = "bambooCompileShader";
        original.access = ACC_PRIVATE | ACC_STATIC | ACC_SYNTHETIC;
        AbstractInsnNode failed = one(original, i -> i.getOpcode() == ATHROW);
        original.instructions.insertBefore(
                failed,
                code(
                        new VarInsnNode(ILOAD, 3),
                        call(
                                "com/mojang/blaze3d/platform/GlStateManager",
                                "glDeleteShader",
                                "(I)V")));

        MethodNode compile =
                new MethodNode(
                        ACC_PUBLIC | ACC_STATIC, "a", signature, null, new String[] {"gmq$b"});
        LabelNode start = new LabelNode();
        LabelNode finish = new LabelNode();
        LabelNode handler = new LabelNode();
        LabelNode vanilla = new LabelNode();
        Object[] locals = {"akv", "ffk$a", "java/lang/String", "java/lang/String"};
        compile.instructions.add(
                code(
                        load(0),
                        load(2),
                        call(
                                SHADER,
                                "augment",
                                "(Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/String;"),
                        new VarInsnNode(ASTORE, 3),
                        load(2),
                        load(3),
                        new JumpInsnNode(IF_ACMPEQ, vanilla),
                        start,
                        load(0),
                        load(1),
                        load(3),
                        call("ffk", original.name, signature),
                        finish,
                        op(ARETURN),
                        handler,
                        new FrameNode(F_NEW, locals.length, locals, 1, new Object[] {"gmq$b"}),
                        call(SHADER, "fallback", "(Ljava/lang/Exception;)V"),
                        vanilla,
                        frame(locals),
                        load(0),
                        load(1),
                        load(2),
                        call("ffk", original.name, signature),
                        op(ARETURN)));
        compile.tryCatchBlocks.add(new TryCatchBlockNode(start, finish, handler, "gmq$b"));
        tree.methods.add(compile);
    }

    private static void shaderProgram(ClassNode tree) {
        MethodNode create = method(tree, "a", "(Lffk;Lffk;Lfga;)Lglj;");
        String state = "com/mojang/blaze3d/platform/GlStateManager";
        AbstractInsnNode link = one(create, i -> calls(i, state, "glLinkProgram", "(I)V"));
        create.instructions.insertBefore(
                link,
                code(
                        op(DUP),
                        load(0),
                        invoke("ffk", "a", "()Lakv;"),
                        call(SHADER, "bindSectionAttribute", "(ILjava/lang/Object;)V")));
    }

    private static LabelNode nextLabel(AbstractInsnNode current) {
        for (AbstractInsnNode node = current.getNext(); node != null; node = node.getNext()) {
            if (node instanceof LabelNode label) {
                return label;
            }
        }
        throw new IllegalStateException("missing branch label");
    }

    private static FrameNode followingFrame(LabelNode label) {
        for (AbstractInsnNode node = label.getNext();
                node != null && node.getOpcode() < 0;
                node = node.getNext()) {
            if (node instanceof FrameNode frame) {
                return frame;
            }
        }
        throw new IllegalStateException("missing loop stack map");
    }

    private static AbstractInsnNode one(
            MethodNode method, java.util.function.Predicate<AbstractInsnNode> predicate) {
        var matches = Arrays.stream(method.instructions.toArray()).filter(predicate).toList();
        if (matches.size() != 1) {
            throw new IllegalStateException(
                    "unexpected hook count in " + method.name + method.desc);
        }
        return matches.get(0);
    }

    private static MethodNode method(ClassNode tree, String name, String signature) {
        return tree.methods.stream()
                .filter(m -> m.name.equals(name) && m.desc.equals(signature))
                .findFirst()
                .orElseThrow(() -> new IllegalStateException(tree.name + "." + name + signature));
    }

    private static boolean calls(
            AbstractInsnNode node, String owner, String name, String descriptor) {
        return node instanceof MethodInsnNode call
                && owner.equals(call.owner)
                && name.equals(call.name)
                && descriptor.equals(call.desc);
    }

    private static InsnList code(AbstractInsnNode... nodes) {
        InsnList result = new InsnList();
        for (AbstractInsnNode node : nodes) {
            result.add(node);
        }
        return result;
    }

    private static FrameNode frame(Object... locals) {
        return new FrameNode(F_NEW, locals.length, locals, 0, null);
    }

    private static VarInsnNode load(int slot) {
        return new VarInsnNode(ALOAD, slot);
    }

    private static InsnNode op(int opcode) {
        return new InsnNode(opcode);
    }

    private static FieldInsnNode get(String owner, String field, String type) {
        return new FieldInsnNode(GETFIELD, owner, field, type);
    }

    private static FieldInsnNode put(String owner, String field, String type) {
        return new FieldInsnNode(PUTFIELD, owner, field, type);
    }

    private static MethodInsnNode call(String owner, String name, String signature) {
        return new MethodInsnNode(INVOKESTATIC, owner, name, signature, false);
    }

    private static MethodInsnNode invoke(String owner, String name, String signature) {
        return new MethodInsnNode(INVOKEVIRTUAL, owner, name, signature, false);
    }
}
