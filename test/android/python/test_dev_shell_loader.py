"""Exercise the real development Application and bootstrap with a host JVM and two JNI libraries."""

import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[3]
SHELL = ROOT / "android/dev-shell"
SCRATCH = ROOT / "target/android-dev-shell-tests"
JAVA = Path(shutil.which("javac") or "javac").resolve().parents[1]

# Replace Android framework calls only. The JVM links the actual bootstrap and JNI symbols.
STUBS = {
    "android.app.Application": """
        import java.io.File;
        import android.content.pm.ApplicationInfo;
        public class Application {
            public void onCreate() {}
            public String getPackageName() { return "app"; }
            public static String getProcessName() { return System.getProperty("process"); }
            public File getFilesDir() { return new File("."); }
            public ApplicationInfo getApplicationInfo() { return new ApplicationInfo(); }
        }
    """,
    "android.content.pm.ApplicationInfo": """
        public class ApplicationInfo {
            public static final int FLAG_DEBUGGABLE = 2;
            public int flags = Boolean.getBoolean("debug") ? FLAG_DEBUGGABLE : 0;
            public String nativeLibraryDir = System.getProperty("java.library.path");
        }
    """,
    "android.os.Looper": """
        public class Looper {
            public static Looper getMainLooper() { return new Looper(); }
        }
    """,
    "android.os.Handler": """
        public class Handler {
            public Handler(Looper looper) {}
            public boolean postDelayed(Runnable task, long delay) {
                if (!Boolean.getBoolean("interrupted")) task.run();
                return true;
            }
        }
    """,
    "android.util.Log": """
        public class Log {
            public static int i(String tag, String msg) {
                System.out.println(tag + " " + msg);
                return 0;
            }
            public static int w(String tag, String msg, Throwable... error) { return 0; }
        }
    """,
}

PROBE = """
import com.eurya0x13.bamboo.launcher.DevApplication;

class Probe {
    static native int service();
    static native int activity();

    public static void main(String[] args) {
        new DevApplication().onCreate();
        if (!"app".equals(System.getProperty("process"))) return;

        System.out.println(service());
        System.loadLibrary("bamboo_bootstrap");
        System.out.println(activity());
    }
}
"""

BOOTSTRAP = """
#include "bootstrap.c"

JNIEXPORT jint JNICALL Java_Probe_activity(JNIEnv *env, jclass cls) {
    int result = 0;
    ANativeActivity_onCreate(&result, &result, sizeof(result));
    return result;
}
"""

LAUNCHER = """
#include <jni.h>

JNIEXPORT jint JNICALL Java_Probe_service(JNIEnv *env, jclass cls) { return ID; }

#ifndef NO_ENTRY
void ANativeActivity_onCreate(int *activity, void *state, size_t size) {
    if (state == activity && size == sizeof(int)) *activity = ID;
}
#endif

#ifdef BAD_JNI
JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM *vm, void *reserved) { return JNI_ERR; }
#endif
"""


class DevShellTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        SCRATCH.mkdir(exist_ok=True, parents=True)
        temp = tempfile.TemporaryDirectory(dir=SCRATCH)
        cls.addClassCleanup(temp.cleanup)
        cls.work = Path(temp.name)
        cls.env = dict(os.environ, TMPDIR=temp.name)
        (cls.work / "android").mkdir()
        (cls.work / "android/log.h").write_text("#define __android_log_print(...) (void)0\n")
        (cls.work / "android/native_activity.h").write_text("""
            #include <stddef.h>
            typedef int ANativeActivity;
            typedef void ANativeActivity_createFunc(int *, void *, size_t);
            static void ANativeActivity_finish(int *a) { *a = -1; }
        """)

        for name, body in STUBS.items():
            package, filename = name.rsplit(".", 1)
            (cls.work / (filename + ".java")).write_text("package " + package + ";\n" + body)

        (cls.work / "Probe.java").write_text(PROBE)
        subprocess.run([
            "javac", "-J-XX:-UsePerfData", f"-J-Djava.io.tmpdir={temp.name}", "--release", "8",
            "-d", ".", SHELL / "DevApplication.java", *cls.work.glob("*.java"),
        ], cwd=cls.work, env=cls.env, check=True)

        for name, source, flags in (
            ("libbamboo_bootstrap.so", BOOTSTRAP, []),
            ("libbamboo_launcher.so", LAUNCHER, ["-DID=1"]),
            ("override.so", LAUNCHER, ["-DID=2"]),
            ("missing.so", LAUNCHER, ["-DID=3", "-DNO_ENTRY"]),
            ("broken.so", LAUNCHER, ["-DID=4", "-DBAD_JNI"]),
        ):
            subprocess.run([
                "cc", "-shared", "-fPIC", "-I.", f"-I{SHELL}", f"-I{JAVA}/include",
                f"-I{JAVA}/include/linux", *flags, "-x", "c", "-", "-ldl", "-o", name,
            ], input=source, text=True, cwd=cls.work, env=cls.env, check=True)

    def setUp(self):
        temp = tempfile.TemporaryDirectory(dir=self.work)
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.directory = self.root / "bamboo-dev"
        self.directory.mkdir(mode=0o700)
        self.active = self.directory / "active"

    def deploy(self, source="override.so"):
        payload = (self.work / source).read_bytes()
        self.digest = hashlib.sha256(payload).hexdigest()
        self.library = self.directory / f"libbamboo_launcher-{self.digest}.so"
        self.library.write_bytes(payload)
        self.library.chmod(0o400)
        self.active.write_text(self.digest + "\n")
        self.active.chmod(0o400)

    def launch(self, expected=1, process="app", debug=True, interrupted=False):
        result = subprocess.run([
            "java", "-XX:-UsePerfData", f"-Djava.io.tmpdir={self.work}",
            f"-Djava.library.path={self.work}", f"-Dprocess={process}", f"-Ddebug={debug}",
            f"-Dinterrupted={interrupted}", "-cp", self.work, "Probe",
        ], cwd=self.root, env=self.env, text=True, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        if process != "app":
            self.assertEqual(result.stdout, "")
            return
        label = self.digest if expected == 2 else "bundled"
        lines = [f"BambooDev loaded {label}", str(expected), str(expected)]
        self.assertEqual(result.stdout.splitlines(), lines)

    def test_process_and_debug_gate(self):
        self.launch()
        self.deploy()
        self.launch(process="app:game")
        self.launch(process="app:terracotta")
        self.launch(debug=False)
        self.launch(2)
        self.launch(2, interrupted=True)
        self.launch()
        (self.directory / "pending").unlink()
        self.launch(2)

    def test_reject_mutable_linked_and_mismatched_files(self):
        self.deploy()
        for path in (self.library, self.active, self.directory):
            mode = path.stat().st_mode
            path.chmod(0o755 if path.is_dir() else 0o600)
            self.launch()
            path.chmod(mode)
            saved = path.rename(self.root / "saved")
            path.symlink_to(saved)
            self.launch()
            path.unlink()
            saved.rename(path)

        self.library.unlink()
        self.launch()
        self.library.write_bytes((self.work / "libbamboo_launcher.so").read_bytes())
        self.library.chmod(0o400)
        self.launch()
        self.assertFalse((self.directory / "pending").exists())

    def test_strict_digest(self):
        self.deploy()
        for value in (self.digest, self.digest.upper() + "\n", self.digest + "\n\n", "../\n"):
            self.active.unlink()
            self.active.write_text(value)
            self.active.chmod(0o400)
            self.launch()

    def test_missing_entry(self):
        self.deploy("missing.so")
        self.launch()

    def test_failed_jni_registration(self):
        self.deploy("broken.so")
        self.launch()


if __name__ == "__main__":
    unittest.main()
