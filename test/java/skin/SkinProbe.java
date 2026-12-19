import java.net.Proxy;
import java.util.Map;
import java.util.UUID;

// Run with -javaagent:bamboo-skin.jar and a game version's authlib classpath.
public class SkinProbe {
    public static void main(String[] args) throws Exception {
        String auth = "com.mojang.authlib.";
        Class<?> profile = Class.forName(auth + "GameProfile");
        Object self = profile.getConstructor(UUID.class, String.class)
            .newInstance(UUID.fromString(System.getProperty("bamboo.skin.uuid")), "Self");
        Object other = profile.getConstructor(UUID.class, String.class)
            .newInstance(UUID.randomUUID(), "Other");
        Object skin, cape;

        if (args[0].equals("modern")) {
            Class<?> discovery = Class.forName(auth + "services.MinecraftServicesDiscoveryService");
            Object offline;

            try {
                offline = discovery.getMethod("createOffline", Proxy.class, String.class)
                    .invoke(null, Proxy.NO_PROXY, "test");
            } catch (NoSuchMethodException earlier) {
                offline = discovery.getMethod("createOffline", Proxy.class).invoke(null, Proxy.NO_PROXY);
            }

            Object service = discovery.getMethod("createMinecraftSessionService").invoke(offline);
            java.lang.reflect.Method packed = service.getClass().getMethod("getPackedTextures", profile);
            if (packed.invoke(service, other) != null) throw new AssertionError("other");

            Object marker = packed.invoke(service, self);
            Object textures = service.getClass().getMethod("unpackTextures", marker.getClass())
                .invoke(service, marker);
            cape = textures.getClass().getMethod("cape").invoke(textures);
            skin = textures.getClass().getMethod("skin").invoke(textures);
        } else {
            Class<?> authService = Class.forName(auth + "yggdrasil.YggdrasilAuthenticationService");
            Object offline;

            try {
                offline = authService.getConstructor(Proxy.class).newInstance(Proxy.NO_PROXY);
            } catch (NoSuchMethodException earlier) {
                offline = authService.getConstructor(Proxy.class, String.class).newInstance(Proxy.NO_PROXY, "test");
            }

            Object service = authService.getMethod("createMinecraftSessionService").invoke(offline);
            java.lang.reflect.Method get = service.getClass().getMethod("getTextures", profile, boolean.class);
            if (!((Map<?, ?>)get.invoke(service, other, false)).isEmpty()) throw new AssertionError("other");

            Map<?, ?> textures = (Map<?, ?>)get.invoke(service, self, false);
            Class<?> type = Class.forName(auth + "minecraft.MinecraftProfileTexture$Type");
            skin = textures.get(type.getField("SKIN").get(null));
            cape = textures.get(type.getField("CAPE").get(null));
        }

        if (!System.getProperty("bamboo.skin.url").equals(skin.getClass().getMethod("getUrl").invoke(skin))
            || !System.getProperty("bamboo.skin.model").equals(
                skin.getClass().getMethod("getMetadata", String.class).invoke(skin, "model")))
            throw new AssertionError("texture");

        String expected = System.getProperty("bamboo.cape.url");
        Object actual = cape == null ? null : cape.getClass().getMethod("getUrl").invoke(cape);
        if (!java.util.Objects.equals(expected, actual)) throw new AssertionError("cape");

        System.out.println("PASS " + skin.getClass().getMethod("getHash").invoke(skin));
    }
}
