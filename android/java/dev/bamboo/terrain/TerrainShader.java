package dev.bamboo.terrain;

/** Adds a section offset to the game's terrain vertex shader when drawing a region. */
public final class TerrainShader {
    private static final String TERRAIN = "minecraft:core/terrain";
    static final int SECTION_ATTRIBUTE = 5;

    private TerrainShader() {}

    public static String augment(Object id, String original) {
        String position = "in vec3 Position;";
        String offset = "vec3 pos = Position + ModelOffset;";
        if (!TerrainRenderer.ENABLED
                || !TERRAIN.equals(id.toString())
                || !original.contains(position)
                || !original.contains(offset)
                || original.contains("BambooSection")) {
            return original;
        }
        return original.replace(
                        position,
                        position + "\nin float BambooSection;\nuniform int BambooUseRegion;")
                .replace(
                        offset,
                        offset
                                + """

if (BambooUseRegion != 0) {
    int section = int(BambooSection);
    vec3 localOrigin = vec3(section & 3, (section >> 2) & 3, section >> 4) * 16.0;
    pos = (Position + localOrigin) + ModelOffset;
}
""");
    }

    public static void bindSectionAttribute(int program, Object vertexShader) {
        if (TerrainRenderer.ENABLED && TERRAIN.equals(vertexShader.toString())) {
            org.lwjgl.opengl.GL20C.glBindAttribLocation(
                    program, SECTION_ATTRIBUTE, "BambooSection");
        }
    }

    public static void fallback(Exception error) {
        System.err.println("Bamboo terrain: using original shader (" + error.getMessage() + ")");
    }
}
