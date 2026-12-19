package dev.bamboo.terrain;

import java.io.BufferedReader;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** Symbols shared by the verified client and the class definitions supplied by its loader. */
record StartupNames(String client, String renderer, String overlay, String loadingOverlay,
        String reload, String simple, String gameLoaded, String getOverlay, String progress,
        String render, String renderDesc, boolean completionCallback, String level) {
    static final StartupNames NAMED = new StartupNames("net/minecraft/client/Minecraft",
            "net/minecraft/client/renderer/GameRenderer",
            "net/minecraft/client/gui/screens/Overlay",
            "net/minecraft/client/gui/screens/LoadingOverlay",
            "net/minecraft/server/packs/resources/ReloadInstance",
                    "net/minecraft/server/packs/resources/SimpleReloadInstance",
            "isGameLoadFinished", "getOverlay", "getActualProgress", "render",
            "(Lnet/minecraft/client/DeltaTracker;Z)V", false,
            "net/minecraft/client/multiplayer/ClientLevel");

    String completionDescriptor() {
        return completionCallback ? "()V" : "()Z";
    }

    StartupNames named() {
        return new StartupNames(NAMED.client, NAMED.renderer, NAMED.overlay,
                NAMED.loadingOverlay, NAMED.reload, NAMED.simple,
                completionCallback ? "onGameLoadFinished" : NAMED.gameLoaded,
                NAMED.getOverlay, NAMED.progress, NAMED.render,
                renderArgument(renderDesc) == null ? renderDesc : NAMED.renderDesc,
                completionCallback, NAMED.level);
    }

    private static final class Translation {
        final Map<String, String> classes = new HashMap<>();
        String loaded, overlayGetter, progress, render, renderDesc;
        boolean completionCallback;

        boolean relevant(StartupNames src, String owner) {
            return owner.equals(src.level) || owner.equals(src.client) ||
                    owner.equals(src.renderer) || owner.equals(src.overlay) ||
                    owner.equals(src.loadingOverlay) || owner.equals(src.reload) ||
                    owner.equals(src.simple) || owner.equals(renderArgument(src.renderDesc));
        }

        void translateMethod(StartupNames src, String owner, String desc, String name,
                String value) {
            if (owner.equals(src.client) && desc.equals(src.completionDescriptor()) &&
                    name.equals(src.gameLoaded))
                loaded = value;

            if (owner.equals(src.client) && desc.equals("()L" + src.overlay + ";") &&
                    name.equals(src.getOverlay))
                overlayGetter = value;

            if (owner.equals(src.reload) && desc.equals("()F") && name.equals(src.progress))
                progress = value;

            if (owner.equals(src.renderer) && desc.equals(src.renderDesc) &&
                    name.equals(src.render))
                render = value;
        }

        StartupNames finish(StartupNames src) {
            if (!classes.keySet().containsAll(List.of(src.client, src.renderer, src.overlay,
                    src.loadingOverlay, src.reload, src.simple)) || loaded == null ||
                    overlayGetter == null || progress == null || render == null)
                return null;

            String argument = renderArgument(renderDesc);
            String descriptor = renderDesc;

            if (argument != null) {
                String mapped = classes.get(argument);
                if (mapped == null) return null;
                descriptor = renderDesc.replace("L" + argument + ";", "L" + mapped + ";");
            }

            return new StartupNames(classes.get(src.client), classes.get(src.renderer),
                    classes.get(src.overlay), classes.get(src.loadingOverlay),
                    classes.get(src.reload), classes.get(src.simple), loaded, overlayGetter,
                    progress, render, descriptor, completionCallback, classes.get(src.level));
        }
    }

    private static String renderArgument(String descriptor) {
        return descriptor.startsWith("(L") ? descriptor.substring(2, descriptor.indexOf(';'))
                : null;
    }

    static StartupNames mojang(Path file) throws IOException {
        if (file == null) return NAMED;

        Translation names = new Translation();
        String completion = null;
        try (BufferedReader in = Files.newBufferedReader(file)) {
            String owner = "";
            for (String line; (line = in.readLine()) != null;) {
                if (line.isEmpty() || line.startsWith("#")) continue;
                if (!Character.isWhitespace(line.charAt(0))) {
                    int arrow = line.indexOf(" -> ");
                    owner = "";
                    if (arrow < 0 || !line.endsWith(":")) continue;

                    owner = line.substring(0, arrow).replace('.', '/');

                    if (names.relevant(NAMED, owner))
                        names.classes.put(owner,
                                line.substring(arrow + 4, line.length() - 1).replace('.', '/'));
                } else if (owner.equals(NAMED.client) || owner.equals(NAMED.reload) ||
                        owner.equals(NAMED.renderer)) {
                    int arrow = line.lastIndexOf(" -> ");
                    if (arrow < 0) continue;

                    String signature = line.substring(0, arrow);
                    String value = line.substring(arrow + 4);

                    if (owner.equals(NAMED.client) &&
                            signature.endsWith("boolean isGameLoadFinished()"))
                        names.loaded = value;

                    if (owner.equals(NAMED.client) &&
                            signature.endsWith("void onGameLoadFinished()"))
                        completion = value;

                    if (owner.equals(NAMED.client) && signature.endsWith(
                            "net.minecraft.client.gui.screens.Overlay getOverlay()"))
                        names.overlayGetter = value;

                    if (owner.equals(NAMED.reload) &&
                            signature.endsWith("float getActualProgress()"))
                        names.progress = value;

                    if (owner.equals(NAMED.renderer) && signature.endsWith(
                            "void render(net.minecraft.client.DeltaTracker,boolean)")) {
                        names.render = value;
                        names.renderDesc = NAMED.renderDesc;
                    }

                    if (owner.equals(NAMED.renderer) &&
                            signature.endsWith("void render(float,long,boolean)")) {
                        names.render = value;
                        names.renderDesc = "(FJZ)V";
                    }
                }
            }
        }

        if (names.loaded == null && completion != null) {
            names.loaded = completion;
            names.completionCallback = true;
        }

        return names.finish(NAMED);
    }

    /**
     * Production Knot uses either official -> intermediary (Tiny v1) or official -> hashed (Tiny
     * v2).
     */
    StartupNames tiny(BufferedReader in) throws IOException {
        String header = in.readLine();
        boolean v1 = "v1\tofficial\tintermediary".equals(header);
        if (!v1 && !"tiny\t2\t0\tofficial\thashed".equals(header)) return null;

        Translation names = new Translation();
        names.renderDesc = renderDesc;
        names.completionCallback = completionCallback;
        String owner = "";
        String ownerClass = v1 ? "CLASS\t" : "c\t";
        String ownerMethod = v1 ? "METHOD\t" : "\tm\t";

        for (String line; (line = in.readLine()) != null;) {
            if (line.startsWith(ownerClass)) {
                String[] fields = line.split("\t", -1);
                owner = fields.length == 3 ? fields[1] : "";
                if (names.relevant(this, owner)) names.classes.put(owner, fields[2]);
            } else if ((owner.equals(client) || owner.equals(reload) || owner.equals(renderer)) &&
                    line.startsWith(ownerMethod)) {
                String[] fields = line.split("\t", -1);
                if (fields.length != 5 || v1 && !owner.equals(fields[1])) continue;
                names.translateMethod(this, owner, fields[2], fields[3], fields[4]);
            }
        }

        return names.finish(this);
    }

    /** Forge's merged TSRG keeps Mojang class names alongside SRG member names. */
    StartupNames srg(Path path) throws IOException {
        Translation names = new Translation();
        names.renderDesc = renderDesc;
        names.completionCallback = completionCallback;
        try (BufferedReader in = Files.newBufferedReader(path)) {
            if (!"tsrg2 left right".equals(in.readLine())) return null;

            String owner = "";
            for (String line; (line = in.readLine()) != null;) {
                if (line.isEmpty() || line.startsWith("\t\t")) continue;
                if (line.charAt(0) != '\t') {
                    String[] fields = line.split(" ");
                    owner = fields.length == 2 && names.relevant(this, fields[0]) ? fields[0] : "";
                    if (!owner.isEmpty()) names.classes.put(owner, fields[1]);
                } else if (owner.equals(client) || owner.equals(reload) || owner.equals(renderer)) {
                    String[] fields = line.substring(1).split(" ");
                    if (fields.length == 3)
                        names.translateMethod(this, owner, fields[1], fields[0], fields[2]);
                }
            }
        }

        return names.finish(this);
    }
}
