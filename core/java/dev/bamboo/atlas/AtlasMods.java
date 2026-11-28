package dev.bamboo.atlas;

/** Resolved mods that take precedence over Bamboo's atlas hooks. */
public final class AtlasMods {
    public static final String OPTIFINE = "optifine";
    private static final String[] MODS = {"sodium", OPTIFINE};

    @FunctionalInterface
    public interface Lookup<E extends Exception> {
        boolean contains(String id) throws E;
    }

    private AtlasMods() {}

    public static <E extends Exception> boolean shouldSkip(String loader, Lookup<E> mods) throws E {
        for (String id : MODS) {
            if (mods.contains(id)) {
                System.err.println("Bamboo atlas: disabled for " + id + " (" + loader + ")");
                return true;
            }
        }
        return false;
    }
}
