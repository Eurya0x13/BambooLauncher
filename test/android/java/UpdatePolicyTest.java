package com.eurya0x13.bamboo.launcher;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.util.Arrays;

import com.eurya0x13.bamboo.launcher.UpdatePolicy.Package;

public final class UpdatePolicyTest {
    private static final byte[] SIGNER = {1, 2, 3};
    private static final Package CURRENT = new Package("launcher", "1.0.0", 100, false, SIGNER);
    private static final String HASH =
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    private static boolean accepts(String name, String version, long code, boolean debug,
            byte[] signer) {
        return UpdatePolicy.accepts(CURRENT, new Package(name, version, code, debug, signer),
                "1.1.0");
    }

    private static boolean copy(String bytes, long size, String hash) throws Exception {
        byte[] source = bytes.getBytes("UTF-8");
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        boolean valid = UpdatePolicy.copy(new ByteArrayInputStream(source), out, size, hash);

        if (valid) assert Arrays.equals(source, out.toByteArray());

        return valid;
    }

    public static void main(String[] args) throws Exception {
        assert accepts("launcher", "1.1.0", 101, false, SIGNER.clone());
        assert !accepts("other", "1.1.0", 101, false, SIGNER);
        assert !accepts("launcher", "1.1.1", 101, false, SIGNER);
        assert !accepts("launcher", "1.1.0", 100, false, SIGNER);
        assert !accepts("launcher", "1.1.0", 99, false, SIGNER);
        assert !accepts("launcher", "1.1.0", 101, true, SIGNER);
        assert !accepts("launcher", "1.1.0", 101, false, null);
        assert !accepts("launcher", "1.1.0", 101, false, new byte[]{1, 2, 4});
        assert !UpdatePolicy.accepts(CURRENT, null, "1.1.0");
        assert !UpdatePolicy.accepts(new Package("launcher", "1.0.0", 100, true, SIGNER),
                new Package("launcher", "1.1.0", 101, false, SIGNER), "1.1.0");
        assert copy("abc", 3, HASH);
        assert !copy("abd", 3, HASH);
        assert !copy("abc", 3, "bad");
        assert !copy("ab", 3, HASH);
        assert !copy("abcd", 3, HASH);
        assert !copy("abc", UpdatePolicy.LIMIT + 1, HASH);
        System.out.println("Android update policy OK");
    }
}
