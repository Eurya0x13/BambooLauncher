import java.awt.image.BufferedImage;
import java.io.File;
import javax.imageio.ImageIO;

/** Verifies the visible Vulkan probe frames, including their orientation. */
final class VulkanProbePixels {
    private static final int[][] CORNERS = {
        {0xff0000, 0x00ff00, 0x0000ff, 0xffff00},
        {0x0000ff, 0xff0000, 0x00ff00, 0xff00ff},
    };

    public static void main(String[] args) throws Exception {
        if (args.length != 3 || (!args[0].equals("draw") && !args[0].equals("clear")))
            throw new IllegalArgumentException(
                    "Use draw or clear followed by the initial and resumed screenshots");

        boolean draw = args[0].equals("draw");
        for (int phase = 0; phase < CORNERS.length; phase++) {
            File file = new File(args[phase + 1]);
            BufferedImage image = ImageIO.read(file);
            int width = image.getWidth();
            int height = image.getHeight();

            if (draw) {
                for (int corner = 0; corner < CORNERS[phase].length; corner++) {
                    int x = width * (corner % 2 == 0 ? 1 : 3) / 4;
                    int y = height * (corner < 2 ? 1 : 3) / 4;
                    check(file, image, x, y, CORNERS[phase][corner]);
                }

                check(file, image, width / 2, height / 2, 0);
            } else {
                for (int column = 1; column <= 3; column++)
                    check(file, image, width * column / 4, height / 2,
                            phase == 0 ? 0x00ff00 : 0x0000ff);
            }

            System.out.printf("%s %dx%d %s pattern passed%n", file, width, height, args[0]);
        }
    }

    private static void check(File file, BufferedImage image, int x, int y, int expected) {
        int pixel = image.getRGB(x, y) & 0xffffff;
        if (pixel != expected) throw new AssertionError(
            String.format("%s pixel (%d,%d) is %06x, expected %06x", file, x, y, pixel, expected));
    }
}
