package dev.bamboo.game;

public class OutputDefaultsTest {
    public static void main(String[] args) {
        for (String invalid : new String[]{null, "", "-1", "0", "?", "2147483648"}) {
            if (OpenALOutput.positiveInt(invalid) != 0) throw new AssertionError(invalid);
        }

        for (int value : new int[]{192, 240, 256, 44100, 48000}) {
            if (OpenALOutput.positiveInt(" " + value + " ") != value)
                throw new AssertionError(value);
        }

        System.out.println("Android output property parsing passed");
    }
}
