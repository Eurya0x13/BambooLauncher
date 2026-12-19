package dev.bamboo.input;

import java.io.InputStream;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.FrameNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;

public final class TextWidgetPatchTest {
    public static void main(String[] args) throws Exception {
        for (String client : args) checkClient(client);

        ClassNode editor = new ClassNode();
        try (InputStream fixture = Editor.class.getResourceAsStream(
                "TextWidgetPatchTest$Editor.class")) {
            new ClassReader(fixture).accept(editor, 0);
        }
        MethodNode click = clickMethod(editor);
        AbstractInsnNode frame = click.instructions.getLast();
        while (frame != null && !(frame instanceof FrameNode)) frame = frame.getPrevious();
        if (frame == null) throw new AssertionError("Missing join frame in fixture");

        // Like obfuscated EditBox, this join returns with all receiver and argument slots dead.
        click.instructions.set(frame, new FrameNode(Opcodes.F_FULL, 0, null, 0, null));
        ClassWriter writer = new ClassWriter(0);
        editor.accept(writer);
        byte[] original = writer.toByteArray();
        verifyClicks(original);

        byte[] patched = TextWidgetPatch.transform(original);
        if (patched == null) throw new AssertionError("Editor went unpatched");

        verifyClicks(patched);

        ClassNode transformed = new ClassNode();
        new ClassReader(patched).accept(transformed, 0);
        int hooks = 0;
        for (AbstractInsnNode instruction : clickMethod(transformed).instructions) {
            if (instruction instanceof MethodInsnNode) {
                MethodInsnNode call = (MethodInsnNode) instruction;
                if (call.owner.equals("dev/bamboo/startup/StartupSignals")
                        && call.name.equals("textInputClicked")) hooks++;
            }
        }

        if (hooks != 1) throw new AssertionError("Expected one click notification, got " + hooks);
    }

    private static void checkClient(String client) throws Exception {
        try (java.util.zip.ZipFile jar = new java.util.zip.ZipFile(client)) {
            for (String name : new String[]{"EditBox", "MultiLineEditBox"}) {
                String path = "net/minecraft/client/gui/components/" + name + ".class";
                try (InputStream input = jar.getInputStream(jar.getEntry(path))) {
                    byte[] patched = TextWidgetPatch.transform(input.readAllBytes());
                    if (patched == null) throw new AssertionError("No click hook in " + name);

                    ClassNode widget = new ClassNode();
                    new ClassReader(patched).accept(widget, 0);
                    int hooks = 0;
                    for (MethodNode method : widget.methods) {
                        for (AbstractInsnNode op : method.instructions) {
                            if (op instanceof MethodInsnNode call &&
                                    call.name.equals("textInputClicked")) {
                                if (!method.name.equals("onClick"))
                                    throw new AssertionError(method.name);
                                hooks++;
                            }
                        }
                    }

                    if (hooks != 1) throw new AssertionError(name + " hooks=" + hooks);
                }
            }
        }
    }

    private static MethodNode clickMethod(ClassNode widget) {
        return widget.methods.stream().filter(method -> method.name.equals("onClick"))
                .findFirst().orElseThrow(AssertionError::new);
    }

    private static void verifyClicks(byte[] code) throws ReflectiveOperationException {
        Class<?> editor = new ClassLoader(TextWidgetPatchTest.class.getClassLoader()) {
            Class<?> defineEditor() {
                return defineClass(null, code, 0, code.length);
            }
        }.defineEditor();
        Object widget = editor.getConstructor().newInstance();
        java.lang.reflect.Method click = editor.getMethod("onClick", Click.class, boolean.class);

        click.invoke(widget, new Click(), true);
        if (editor.getField("caret").getInt(widget) != 7) throw new AssertionError("Click changed");

        click.invoke(widget, new Click(), false);
        if (editor.getField("caret").getInt(widget) != 0) throw new AssertionError("Click changed");
    }

    public static final class Editor {
        public static final String NARRATION_KEY = "gui.narrate.editBox";
        private boolean editable = true;
        private String text = "";
        public int caret;

        public boolean charTyped(char character, int modifiers) {
            if (editable) {
                insert(Character.toString(character));
                return true;
            }

            return false;
        }

        private void insert(String value) {
            text += value;
        }

        public void onClick(Click click, boolean extend) {
            if (extend) {
                caret = (int) click.x();
            } else {
                caret = 0;
            }
        }
    }

    public static final class Click {
        public double x() {
            return 7;
        }
    }
}
