import com.sun.jna.Callback;
import com.sun.jna.Function;
import com.sun.jna.Memory;
import com.sun.jna.Native;
import com.sun.jna.NativeLibrary;
import com.sun.jna.NativeLong;
import com.sun.jna.Pointer;
import java.lang.reflect.Method;

public final class Jna340DispatchTest {
    public interface IntComparator extends Callback {
        int compare(Pointer a, Pointer b);
    }

    private static native int getpid();

    public static void main(String[] args) throws Exception {
        System.setProperty("jna.boot.library.path", args[0]);
        System.setProperty("jna.nosys", "true");
        System.setProperty("jna.nounpack", "true");

        Method nativeVersion = Native.class.getDeclaredMethod("getNativeVersion");
        nativeVersion.setAccessible(true);

        if (!"3.4.0".equals(nativeVersion.invoke(null)) || Native.POINTER_SIZE != 8
                || Native.SIZE_T_SIZE != 8) {
            throw new AssertionError("Expected the LP64 JNA 3.4.0 ABI");
        }

        NativeLibrary libc = NativeLibrary.getInstance("c");
        int pid = libc.getFunction("getpid").invokeInt(new Object[0]);
        Native.register(Jna340DispatchTest.class, libc);

        if (pid <= 0 || getpid() != pid) {
            throw new AssertionError("Native call and direct mapping disagree");
        }

        Native.unregister(Jna340DispatchTest.class);

        Memory values = new Memory(3L * Integer.BYTES);
        values.setInt(0, 9);
        values.setInt(4, -2);
        values.setInt(8, 5);
        IntComparator compare = (a, b) -> Integer.compare(a.getInt(0), b.getInt(0));
        Function sort = libc.getFunction("qsort");
        sort.invokeVoid(new Object[] { values, new NativeLong(3), new NativeLong(Integer.BYTES),
                compare });

        if (values.getInt(0) != -2 || values.getInt(4) != 5 || values.getInt(8) != 9) {
            throw new AssertionError("Native callback failed");
        }

        System.out.println("JNA 3.4.0 LP64 native call, direct mapping and callback passed");
    }
}
