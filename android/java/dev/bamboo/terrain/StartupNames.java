package dev.bamboo.terrain;

import java.io.BufferedReader;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** Symbols shared by the verified client and the class definitions supplied by its loader. */
record StartupNames(String client, String renderer, String overlay, String loadingOverlay, String reload, String simple,
                    String gameLoaded, String getOverlay, String progress, String render, String renderDesc) {
    static final StartupNames NAMED = new StartupNames("net/minecraft/client/Minecraft",
            "net/minecraft/client/renderer/GameRenderer", "net/minecraft/client/gui/screens/Overlay",
            "net/minecraft/client/gui/screens/LoadingOverlay",
            "net/minecraft/server/packs/resources/ReloadInstance",
            "net/minecraft/server/packs/resources/SimpleReloadInstance",
            "isGameLoadFinished", "getOverlay", "getActualProgress", "render", "(Lnet/minecraft/client/DeltaTracker;Z)V");

    private static final class Translation {
        final Map<String, String> classes = new HashMap<>();
        String loaded, overlayGetter, progress, render, renderDesc;

        boolean relevant(StartupNames src, String owner) {
            return owner.equals(src.client) || owner.equals(src.renderer) || owner.equals(src.overlay) || owner.equals(src.loadingOverlay)
                    || owner.equals(src.reload) || owner.equals(src.simple) || owner.equals(renderArgument(src.renderDesc));
        }

        StartupNames finish(StartupNames src) {
            if (!classes.keySet().containsAll(List.of(src.client, src.renderer, src.overlay, src.loadingOverlay, src.reload, src.simple))
                    || loaded == null || overlayGetter == null || progress == null || render == null) return null;
            String argument = renderArgument(renderDesc);
            String descriptor = renderDesc;
            if (argument != null) {
                String mapped = classes.get(argument);
                if (mapped == null) return null;
                descriptor = renderDesc.replace("L" + argument + ";", "L" + mapped + ";");
            }
            return new StartupNames(classes.get(src.client), classes.get(src.renderer), classes.get(src.overlay),
                    classes.get(src.loadingOverlay), classes.get(src.reload), classes.get(src.simple),
                    loaded, overlayGetter, progress, render, descriptor);
        }
    }

    private static String renderArgument(String descriptor) {
        return descriptor.startsWith("(L") ? descriptor.substring(2, descriptor.indexOf(';')) : null;
    }

    static StartupNames mojang(Path file) throws IOException {
        if (file == null) return NAMED;
        Translation names = new Translation();
        try (BufferedReader in = Files.newBufferedReader(file)) {
            String owner = "";
            for (String line; (line = in.readLine()) != null;) {
                if (line.isEmpty() || line.startsWith("#")) continue;
                if (!Character.isWhitespace(line.charAt(0))) {
                    int arrow = line.indexOf(" -> ");
                    owner = "";
                    if (arrow < 0 || !line.endsWith(":")) continue;
                    owner = line.substring(0, arrow).replace('.', '/');
                    if (names.relevant(NAMED, owner)) names.classes.put(owner, line.substring(arrow + 4, line.length() - 1).replace('.', '/'));
                } else if (owner.equals(NAMED.client) || owner.equals(NAMED.reload) || owner.equals(NAMED.renderer)) {
                    int arrow = line.lastIndexOf(" -> ");
                    if (arrow < 0) continue;
                    String signature = line.substring(0, arrow);
                    String value = line.substring(arrow + 4);
                    if (owner.equals(NAMED.client) && signature.endsWith("boolean isGameLoadFinished()")) names.loaded = value;
                    if (owner.equals(NAMED.client) && signature.endsWith("net.minecraft.client.gui.screens.Overlay getOverlay()")) names.overlayGetter = value;
                    if (owner.equals(NAMED.reload) && signature.endsWith("float getActualProgress()")) names.progress = value;
                    if (owner.equals(NAMED.renderer) && signature.endsWith("void render(net.minecraft.client.DeltaTracker,boolean)")) {
                        names.render = value;
                        names.renderDesc = NAMED.renderDesc;
                    }
                    if (owner.equals(NAMED.renderer) && signature.endsWith("void render(float,long,boolean)")) {
                        names.render = value;
                        names.renderDesc = "(FJZ)V";
                    }
                }
            }
        }
        return names.finish(NAMED);
    }

    /** Production Knot uses either official -> intermediary (Tiny v1) or official -> hashed (Tiny v2). */
    StartupNames tiny(BufferedReader in) throws IOException {
        String header = in.readLine();
        boolean v1 = "v1\tofficial\tintermediary".equals(header);
        if (!v1 && !"tiny\t2\t0\tofficial\thashed".equals(header)) return null;
        Translation names = new Translation();
        names.renderDesc = renderDesc;
        String owner = "";
        String ownerClass = v1 ? "CLASS\t" : "c\t";
        String ownerMethod = v1 ? "METHOD\t" : "\tm\t";
        for (String line; (line = in.readLine()) != null;) {
            if (line.startsWith(ownerClass)) {
                String[] fields = line.split("\t", -1);
                owner = fields.length == 3 ? fields[1] : "";
                if (names.relevant(this, owner)) names.classes.put(owner, fields[2]);
            } else if ((owner.equals(client) || owner.equals(reload) || owner.equals(renderer)) && line.startsWith(ownerMethod)) {
                String[] fields = line.split("\t", -1);
                if (fields.length != 5 || v1 && !owner.equals(fields[1])) continue;
                String desc = fields[2], name = fields[3], value = fields[4];
                if (owner.equals(client) && desc.equals("()Z") && name.equals(gameLoaded)) names.loaded = value;
                if (owner.equals(client) && desc.equals("()L" + overlay + ";") && name.equals(getOverlay)) names.overlayGetter = value;
                if (owner.equals(reload) && desc.equals("()F") && name.equals(progress)) names.progress = value;
                if (owner.equals(renderer) && desc.equals(renderDesc) && name.equals(render)) names.render = value;
            }
        }
        return names.finish(this);
    }
}
