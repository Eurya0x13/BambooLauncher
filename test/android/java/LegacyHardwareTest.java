package dev.bamboo.legacy;

import java.lang.reflect.Method;
import java.util.Arrays;
import java.util.jar.JarFile;
import org.lwjgl.opengl.BambooHardware;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

public final class LegacyHardwareTest {
    public static void main(String[] args) throws Exception {
        try (JarFile client = new JarFile(args[0])) {
            checkPatch(client, "cii", "k", "()Ljava/lang/String;", 1, 0, 0, 0, 0);
            checkPatch(client, "bjd", "c", "()Ljava/util/List;", 0, 2, 0, 0, 3);
            checkPatch(client, "bib", "az", "()V", 0, 0, 1, 1, 0);
        }

        if (args.length > 1) {
            try (JarFile client = new JarFile(args[1])) {
                checkPatch(client, "bqs", "j", "()Ljava/lang/String;", 1, 0, 0, 0, 0);
            }
            System.out.println("Legacy 1.8.9 CPU label adapter passed");
        }

        System.setProperty("bamboo.android.logicalCpus", "8");
        System.setProperty("bamboo.android.soc", "Exynos 9815");
        System.setProperty("bamboo.android.socManufacturer", "Samsung");
        assert BambooHardware.cpuName("16x null").equals("8x Samsung Exynos 9815");

        Method utilization = BambooHardware.class.getDeclaredMethod("usagePercent",
                long.class, long.class, int.class);
        utilization.setAccessible(true);
        assert utilization.invoke(null, 1_000_000_000L, 1_000_000_000L, 8).equals(13);
        assert utilization.invoke(null, 1_000_000_000L, 4_000_000_000L, 8).equals(50);
        assert utilization.invoke(null, 1_000_000_000L, 0L, 8).equals(0);
        assert utilization.invoke(null, 1_000_000_000L, -1L, 8).equals(-1);
        assert utilization.invoke(null, 1_000_000_000L, 1_000_000_000L, 0).equals(-1);
        assert utilization.invoke(null, 16_000_000L, 10_000_000L, 1).equals(63);
        assert utilization.invoke(null, 8_000_000L, 10_000_000L, 1).equals(100);
        System.out.println("Legacy 1.12.2 debug labels, renderer queries, GPU frame hooks and " +
                "utilization scaling passed");
    }

    private static void checkPatch(JarFile client, String owner, String method, String descriptor,
            int... expectedCalls) throws Exception {
        byte[] original;
        try (var entry = client.getInputStream(client.getJarEntry(owner + ".class"))) {
            original = entry.readAllBytes();
        }
        assert LegacyHardwareAgent.patch("unrelated", original) == null;
        byte[] patched = LegacyHardwareAgent.patch(owner, original);
        assert patched != null;
        original[0] ^= 1;
        assert LegacyHardwareAgent.patch(owner, original) == null;
        int[] calls = new int[expectedCalls.length];
        new ClassReader(patched).accept(new ClassVisitor(Opcodes.ASM9) {
            @Override
            public MethodVisitor visitMethod(int access, String name, String desc, String signature,
                    String[] exceptions) {
                boolean target = name.equals(method) && desc.equals(descriptor);

                return new MethodVisitor(Opcodes.ASM9) {
                    @Override
                    public void visitMethodInsn(int op, String owner, String name, String desc,
                            boolean itf) {
                        if (target && owner.equals("bus") && name.equals("u") &&
                                desc.equals("(I)Ljava/lang/String;")) {
                            calls[4]++;
                        }

                        if (!owner.equals("org/lwjgl/opengl/BambooHardware")) return;

                        assert target && op == Opcodes.INVOKESTATIC;

                        switch (name) {
                            case "cpuName":
                                calls[0]++;
                                break;
                            case "addUsageLines":
                                calls[1]++;
                                break;
                            case "beginGpuFrame":
                                assert desc.equals("(Z)V");
                                calls[2]++;
                                break;
                            case "endGpuFrame":
                                assert desc.equals("()V");
                                calls[3]++;
                                break;
                            default: throw new AssertionError(name);
                        }
                    }
                };
            }
        }, 0);
        assert Arrays.equals(calls, expectedCalls) : Arrays.toString(calls);
    }
}
