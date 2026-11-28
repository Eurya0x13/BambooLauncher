package dev.bamboo.terrain;

import static org.objectweb.asm.Opcodes.*;

import org.objectweb.asm.Handle;
import org.objectweb.asm.Type;
import org.objectweb.asm.tree.*;

/** Keeps the terrain layer available when a chunk builder queues its draw state. */
final class ChunkLayerFinish {
    static final String BUILDER = "com/mojang/blaze3d/vertex/BufferBuilder";
    static final String PACK = "net/minecraft/client/renderer/ChunkBufferBuilderPack";
    static final String LAYER = "net/minecraft/client/renderer/RenderType";
    static final String GROUP = "bamboo$groupOpaqueFaces";
    static final String FINISH = "bamboo$finishTerrainLayer";
    private static final String STREAM = "Ljava/util/stream/Stream;";
    private static final String CONSUMER = "Ljava/util/function/Consumer;";
    private static final String FUNCTION = "Ljava/util/function/Function;";
    private static final Handle LAMBDA = new Handle(H_INVOKESTATIC, "java/lang/invoke/LambdaMetafactory", "metafactory",
            "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;"
                    + "Ljava/lang/invoke/MethodType;Ljava/lang/invoke/MethodHandle;Ljava/lang/invoke/MethodType;)"
                    + "Ljava/lang/invoke/CallSite;", false);

    private ChunkLayerFinish() {}

    static boolean install(AtlasMappings names, ClassNode compiler, String compiled, String end) {
        String pack = ref(names, PACK);
        String layer = ref(names, LAYER);
        String lookupDesc = "(" + layer + ")" + ref(names, BUILDER);
        MethodNode compile = method(names, compiler, "compile", "(FFF" + ref(names, compiled) + pack + ")Ljava/util/Set;");
        if (compile == null || compiler.methods.stream().anyMatch(m -> FINISH.equals(m.name))) return false;

        InvokeDynamicInsnNode lookup = null;
        Handle builder = null;
        for (AbstractInsnNode op : compile.instructions) {
            Handle match = reference(names, op, "apply", "(" + pack + ")" + FUNCTION, PACK, "builder", lookupDesc);
            if (match == null) continue;
            AbstractInsnNode map = next(op);
            AbstractInsnNode finish = next(map);
            if (!calls(map, "java/util/stream/Stream", "map", "(" + FUNCTION + ")" + STREAM)
                    || reference(names, finish, "accept", "()" + CONSUMER, BUILDER, end, "()V") == null
                    || !calls(next(finish), "java/util/stream/Stream", "forEach", "(" + CONSUMER + ")V")
                    || lookup != null) return false;
            lookup = (InvokeDynamicInsnNode) op;
            builder = match;
        }
        if (lookup == null) return false;

        String finishDesc = "(" + pack + layer + ")V";
        MethodNode hook = new MethodNode(ACC_PRIVATE | ACC_STATIC | ACC_SYNTHETIC, FINISH, finishDesc, null, null);
        hook.visitVarInsn(ALOAD, 0);
        hook.visitVarInsn(ALOAD, 1);
        hook.visitMethodInsn(INVOKEVIRTUAL, builder.getOwner(), builder.getName(), builder.getDesc(), false);
        hook.visitVarInsn(ALOAD, 1);
        hook.visitMethodInsn(INVOKEVIRTUAL, names.type(BUILDER), GROUP, "(" + layer + ")V", false);
        hook.visitInsn(RETURN);
        compiler.methods.add(hook);

        AbstractInsnNode map = next(lookup);
        compile.instructions.remove(next(map));
        compile.instructions.remove(map);
        compile.instructions.set(lookup, new InvokeDynamicInsnNode("accept", "(" + pack + ")" + CONSUMER,
                LAMBDA, Type.getMethodType("(Ljava/lang/Object;)V"),
                new Handle(H_INVOKESTATIC, compiler.name, FINISH, finishDesc, false),
                Type.getMethodType("(" + layer + ")V")));
        return true;
    }

    private static Handle reference(AtlasMappings names, AbstractInsnNode op, String name, String desc, String owner,
            String member, String memberDesc) {
        if (!(op instanceof InvokeDynamicInsnNode)) return null;
        InvokeDynamicInsnNode dynamic = (InvokeDynamicInsnNode) op;
        if (!dynamic.name.equals(name) || !dynamic.desc.equals(desc) || !LAMBDA.equals(dynamic.bsm)
                || dynamic.bsmArgs.length != 3 || !(dynamic.bsmArgs[1] instanceof Handle)) return null;
        Handle handle = (Handle) dynamic.bsmArgs[1];
        return handle.getTag() == H_INVOKEVIRTUAL && handle.getOwner().equals(names.type(owner))
                && handle.getDesc().equals(memberDesc)
                && member.equals(names.member(handle.getOwner(), handle.getName(), memberDesc)) ? handle : null;
    }

    static MethodNode method(AtlasMappings names, ClassNode type, String member, String desc) {
        return type.methods.stream().filter(m -> m.desc.equals(desc)
                && member.equals(names.member(type.name, m.name, desc))).findFirst().orElse(null);
    }

    static MethodNode override(AtlasMappings names, ClassNode type, String parent, String member, String desc) {
        MethodNode direct = method(names, type, member, desc);
        if (direct != null || !names.type(parent).equals(type.superName)) return direct;
        String inherited = names.runtimeMember(type.superName, member, desc);
        return type.methods.stream().filter(m -> m.desc.equals(desc) && m.name.equals(inherited)).findFirst().orElse(null);
    }

    static boolean calls(AbstractInsnNode op, String owner, String name, String desc) {
        if (!(op instanceof MethodInsnNode)) return false;
        MethodInsnNode call = (MethodInsnNode) op;
        return owner.equals(call.owner) && call.name.equals(name) && desc.equals(call.desc);
    }

    static AbstractInsnNode next(AbstractInsnNode op) {
        if (op == null) return null;
        do op = op.getNext(); while (op != null && op.getOpcode() < 0);
        return op;
    }

    static String ref(AtlasMappings names, String owner) {
        return "L" + names.type(owner) + ";";
    }
}
