import java.net.Proxy;
import java.util.Map;
import java.util.UUID;

// Run with -javaagent:bamboo-skin.jar and a game version's authlib classpath.
public class SkinProbe {
    private static Object session(String auth) throws ReflectiveOperationException {
        Class<?> factory;
        Object offline;
        try {
            factory = Class.forName(auth + "services.MinecraftServicesDiscoveryService");
        } catch (ClassNotFoundException missingDiscovery) {
            factory = Class.forName(auth + "yggdrasil.YggdrasilAuthenticationService");
            try {
                offline = factory.getConstructor(Proxy.class).newInstance(Proxy.NO_PROXY);
            } catch (NoSuchMethodException earlier) {
                offline = factory.getConstructor(Proxy.class, String.class)
                    .newInstance(Proxy.NO_PROXY, "test");
            }
            return factory.getMethod("createMinecraftSessionService").invoke(offline);
        }
        try {
            offline = factory.getMethod("createOffline", Proxy.class, String.class)
                .invoke(null, Proxy.NO_PROXY, "test");
        } catch (NoSuchMethodException earlier) {
            offline = factory.getMethod("createOffline", Proxy.class).invoke(null, Proxy.NO_PROXY);
        }
        return factory.getMethod("createMinecraftSessionService").invoke(offline);
    }

    public static void main(String[] args) throws Exception {
        String auth = "com.mojang.authlib.";
        Class<?> profile = Class.forName(auth + "GameProfile");
        Object self = profile.getConstructor(UUID.class, String.class)
            .newInstance(UUID.fromString(System.getProperty("bamboo.skin.uuid")), "Self");
        Object other = profile.getConstructor(UUID.class, String.class)
            .newInstance(UUID.randomUUID(), "Other");
        Object skin;
        Object cape;
        Object service = session(auth);

        // Packed textures predate the discovery factory. Detect them independently.
        java.lang.reflect.Method packed;
        try {
            packed = service.getClass().getMethod("getPackedTextures", profile);
        } catch (NoSuchMethodException legacy) {
            packed = null;
        }
        if (packed != null) {
            if (packed.invoke(service, other) != null) throw new AssertionError("other");

            Object marker = packed.invoke(service, self);
            Object textures = service.getClass().getMethod("unpackTextures", marker.getClass())
                .invoke(service, marker);
            cape = textures.getClass().getMethod("cape").invoke(textures);
            skin = textures.getClass().getMethod("skin").invoke(textures);
        } else {
            java.lang.reflect.Method get = service.getClass()
                .getMethod("getTextures", profile, boolean.class);
            if (!((Map<?, ?>)get.invoke(service, other, false)).isEmpty())
                throw new AssertionError("other");

            Map<?, ?> textures = (Map<?, ?>)get.invoke(service, self, false);
            Class<?> type = Class.forName(auth + "minecraft.MinecraftProfileTexture$Type");
            skin = textures.get(type.getField("SKIN").get(null));
            cape = textures.get(type.getField("CAPE").get(null));
        }

        Object url = skin.getClass().getMethod("getUrl").invoke(skin);
        if (!System.getProperty("bamboo.skin.url").equals(url)
            || !System.getProperty("bamboo.skin.model").equals(
                skin.getClass().getMethod("getMetadata", String.class).invoke(skin, "model")))
            throw new AssertionError("texture");

        String expected = System.getProperty("bamboo.cape.url");
        Object actual = cape == null ? null : cape.getClass().getMethod("getUrl").invoke(cape);
        if (!java.util.Objects.equals(expected, actual)) throw new AssertionError("cape");

        System.out.println("PASS " + skin.getClass().getMethod("getHash").invoke(skin));
    }
}
