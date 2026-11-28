import com.mojang.blaze3d.platform.NativeImage;
import com.mojang.renderpearl.api.buffers.GpuBufferSlice;
import dev.bamboo.terrain.AnimatedSprites;
import it.unimi.dsi.fastutil.ints.Int2ObjectMap;
import java.util.List;
import net.minecraft.client.renderer.texture.SpriteContents;
import net.minecraft.client.resources.metadata.animation.FrameSize;
import net.minecraft.resources.Identifier;

/** Exercise a non-interpolated reappearance using the official atlas state class. */
public final class BatchedAtlasRefreshTest {
    public static void main(String[] args) throws Exception {
        try (var parent = new SpriteContents(Identifier.withDefaultNamespace("bamboo_atlas_test"),
                new FrameSize(1, 1), new NativeImage(1, 1, true))) {
            verify(parent);
        }
    }

    private static void verify(SpriteContents parent) throws Exception {
        String contents = SpriteContents.class.getName();
        Class<?> frameInfo = Class.forName(contents + "$FrameInfo");
        var frame = frameInfo.getDeclaredConstructor(int.class, int.class);
        frame.setAccessible(true);
        var frames = List.of(frame.newInstance(0, 7), frame.newInstance(1, 5));
        var texture = Class.forName(contents + "$AnimatedTexture").getDeclaredConstructor(
                Class.forName(contents), List.class, int.class, boolean.class);
        texture.setAccessible(true);
        var animation = texture.newInstance(parent, frames, 32, false);
        Class<?> stateClass = Class.forName(contents + "$AnimationState");
        var constructor = stateClass.getDeclaredConstructor(SpriteContents.class, animation.getClass(),
                Int2ObjectMap.class, GpuBufferSlice[].class);
        constructor.setAccessible(true);
        var state = constructor.newInstance(parent, animation, null, null);
        var needsDraw = stateClass.getMethod("needsToDraw");
        var tick = stateClass.getMethod("tick");
        var dirty = stateClass.getDeclaredField("isDirty");
        dirty.setAccessible(true);
        Object atlas = new Object();
        var sprite = AnimatedSprites.register(atlas, atlas);
        stateClass.getField("bambooUsage").set(state, sprite);
        AnimatedSprites.animationTick(sprite, 1, frames.size());
        AnimatedSprites.seenSections(List.of((AnimatedSprites.Section) () -> AnimatedSprites.EMPTY));

        AnimatedSprites.begin(atlas, atlas);
        dirty.setBoolean(state, true);
        check(!(boolean) needsDraw.invoke(state), "Hidden animation was submitted");
        AnimatedSprites.end();

        AnimatedSprites.mark(sprite);
        AnimatedSprites.begin(atlas, atlas);
        tick.invoke(state);
        check(!dirty.getBoolean(state), "Fixture expected no vanilla animation change");
        check((boolean) needsDraw.invoke(state), "Visible animation did not recover its missed upload");
        check(dirty.getBoolean(state), "Deferred upload would draw without choosing the pipeline");
        check((boolean) needsDraw.invoke(state), "A later mip lost the deferred upload");
        AnimatedSprites.end();

        AnimatedSprites.mark(sprite);
        AnimatedSprites.begin(atlas, atlas);
        tick.invoke(state);
        check(!(boolean) needsDraw.invoke(state), "An unchanged frame uploaded again on the next tick");
        AnimatedSprites.end();
    }

    private static void check(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }
}
