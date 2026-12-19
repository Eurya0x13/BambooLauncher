package com.eurya0x13.bamboo.launcher;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;

final class UpdatePolicy {
    private UpdatePolicy() {}

    static final long LIMIT = 512L * 1024 * 1024;

    static final class Package {
        final String name, version;
        final long code;
        final boolean debug;
        final byte[] signer;

        Package(String name, String version, long code, boolean debug, byte[] signer) {
            this.name = name;
            this.version = version;
            this.code = code;
            this.debug = debug;
            this.signer = signer;
        }
    }

    static boolean accepts(Package installed, Package apk, String version) {
        return installed != null && apk != null && !installed.debug && !apk.debug
                && installed.name.equals(apk.name)
                && version != null && version.matches("[0-9]+[.][0-9]+[.][0-9]+")
                && version.equals(apk.version) && apk.code > installed.code
                && installed.signer != null && installed.signer.length > 0 && apk.signer != null
                && MessageDigest.isEqual(installed.signer, apk.signer);
    }

    // Hash the actual bytes written to the installer, including on retries.
    static boolean copy(InputStream in, OutputStream out, long size, String hash)
            throws IOException, NoSuchAlgorithmException {
        if (size <= 0 || size > LIMIT || hash == null || !hash.matches("[0-9a-f]{64}"))
            return false;

        MessageDigest sha = MessageDigest.getInstance("SHA-256");
        byte[] buffer = new byte[128 * 1024];
        long count = 0;

        for (int n; (n = in.read(buffer)) != -1; ) {
            count += n;
            if (count > size) return false;

            sha.update(buffer, 0, n);
            out.write(buffer, 0, n);
        }

        if (count != size) return false;

        byte[] actual = sha.digest();
        for (int i = 0; i < actual.length; i++) {
            if ((actual[i] & 255) != Integer.parseInt(hash.substring(i * 2, i * 2 + 2), 16))
                return false;
        }

        return true;
    }
}
