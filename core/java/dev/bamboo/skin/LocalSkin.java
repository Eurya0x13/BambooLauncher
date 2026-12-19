package dev.bamboo.skin;

import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;
import java.util.Collections;
import java.util.HashMap;
import java.util.Map;
import java.util.UUID;
import org.objectweb.asm.*;

/** Override only the local offline player's texture lookup. */
public final class LocalSkin implements ClassFileTransformer, Opcodes {
    private static UUID player;
    private static String url;
    private static String model;
    private static String capeUrl;

    public static void premain(String args, Instrumentation instrumentation) {
        player = UUID.fromString(System.getProperty("bamboo.skin.uuid"));
        url = System.getProperty("bamboo.skin.url");
        model = System.getProperty("bamboo.skin.model");
        capeUrl = System.getProperty("bamboo.cape.url");
        instrumentation.addTransformer(new LocalSkin());
    }

    // Scope the marker to its authlib class loader. Only this exact object may
    // select our local pixels, never a property received from a server.
    private static final ClassValue<Object> markers = new ClassValue<Object>() {
        protected Object computeValue(Class<?> service) {
            try {
                return service.getClassLoader().loadClass("com.mojang.authlib.properties.Property")
                    .getConstructor(String.class, String.class).newInstance("textures", "e30=");
            } catch (ReflectiveOperationException e) {
                throw new IllegalStateException(e);
            }
        }
    };

    public static Object lookup(Class<?> service, Object input, String method) {
        if (input == null) return null;
        try {
            if (method.equals("unpackTextures")) {
                if (input != markers.get(service)) return null;
            } else {
                Object id;
                try {
                    id = input.getClass().getMethod("getId").invoke(input);
                } catch (NoSuchMethodException modern) {
                    id = input.getClass().getMethod("id").invoke(input);
                }

                if (!player.equals(id)) return null;
                if (method.equals("getPackedTextures")) return markers.get(service);
            }

            ClassLoader loader = service.getClassLoader();
            String base = "com.mojang.authlib.minecraft.MinecraftProfileTexture";
            Class<?> texture = loader.loadClass(base);
            Object skin = texture.getConstructor(String.class, Map.class)
                .newInstance(url, Collections.singletonMap("model", model));
            Object cape = capeUrl == null ? null : texture.getConstructor(String.class, Map.class)
                .newInstance(capeUrl, Collections.emptyMap());

            if (method.equals("getTextures")) {
                Object key = loader.loadClass(base + "$Type").getField("SKIN").get(null);
                if (cape == null) return Collections.singletonMap(key, skin);

                Map<Object, Object> textures = new HashMap<>();
                textures.put(key, skin);
                textures.put(loader.loadClass(base + "$Type").getField("CAPE").get(null), cape);

                return textures;
            }

            Class<?> state = loader.loadClass("com.mojang.authlib.SignatureState");

            return loader.loadClass(base + "s").getConstructor(texture, texture, texture, state)
                .newInstance(skin, cape, null, state.getField("UNSIGNED").get(null));
        } catch (ReflectiveOperationException | IllegalStateException e) {
            System.err.println("[Bamboo] Local skin unavailable: " + e);
            return null;
        }
    }

    @Override
    public byte[] transform(ClassLoader loader, String name, Class<?> type,
                            ProtectionDomain domain, byte[] bytes) {
        if (!"com/mojang/authlib/yggdrasil/YggdrasilMinecraftSessionService".equals(name)
                && !"com/mojang/authlib/services/MinecraftServicesSessionService".equals(name))
            return null;

        // Some mod loaders isolate authlib. Never emit a call they cannot resolve.
        try {
            if (loader == null || loader.loadClass(LocalSkin.class.getName()) != LocalSkin.class)
                return null;
        } catch (ClassNotFoundException unavailable) {
            return null;
        }

        ClassReader reader = new ClassReader(bytes);
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        reader.accept(new ClassVisitor(ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(int access, String method, String desc,
                                             String signature, String[] exceptions) {
                MethodVisitor next = super.visitMethod(access, method, desc, signature, exceptions);
                String profile = "Lcom/mojang/authlib/GameProfile;";
                String property = "Lcom/mojang/authlib/properties/Property;";

                if (!(method.equals("getTextures") && desc.equals("(" + profile + "Z)Ljava/util/Map;"))
                        && !(method.equals("getPackedTextures") && desc.equals("(" + profile + ")" + property))
                        && !(method.equals("unpackTextures") && desc.equals("(" + property
                            + ")Lcom/mojang/authlib/minecraft/MinecraftProfileTextures;")))
                    return next;

                return new MethodVisitor(ASM9, next) {
                    @Override
                    public void visitCode() {
                        super.visitCode();
                        Label original = new Label();
                        visitLdcInsn(Type.getObjectType(name));
                        visitVarInsn(ALOAD, 1);
                        visitLdcInsn(method);
                        visitMethodInsn(INVOKESTATIC, "dev/bamboo/skin/LocalSkin", "lookup",
                            "(Ljava/lang/Class;Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/Object;", false);
                        visitInsn(DUP);
                        visitJumpInsn(IFNULL, original);
                        visitTypeInsn(CHECKCAST, Type.getReturnType(desc).getInternalName());
                        visitInsn(ARETURN);
                        visitLabel(original);
                        visitFrame(F_SAME1, 0, null, 1, new Object[]{"java/lang/Object"});
                        visitInsn(POP);
                    }
                };
            }
        }, 0);

        return writer.toByteArray();
    }
}
