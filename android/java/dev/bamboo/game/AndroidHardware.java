package dev.bamboo.game;

import java.util.Collections;
import java.util.List;
import oshi.hardware.CentralProcessor.ProcessorIdentifier;
import oshi.hardware.GraphicsCard;
import oshi.hardware.common.AbstractGraphicsCard;

public final class AndroidHardware {
    private AndroidHardware() {}

    public static ProcessorIdentifier processor(ProcessorIdentifier identifier) {
        String soc = System.getProperty("bamboo.android.soc", "").trim();
        if (known(identifier.getName()) || !known(soc)) {
            return identifier;
        }

        String manufacturer = System.getProperty("bamboo.android.socManufacturer", "").trim();
        String name = soc;

        if (known(manufacturer) &&
                !soc.regionMatches(true, 0, manufacturer, 0, manufacturer.length())) {
            name = manufacturer + " " + soc;
        }

        // Some OSHI builds return a null vendor for ARM implementer IDs, but
        // ProcessorIdentifier's constructor requires a non-null vendor.
        String vendor = identifier.getVendor();
        if (vendor == null) {
            vendor = known(manufacturer) ? manufacturer : "";
        }

        return new ProcessorIdentifier(vendor, name, identifier.getFamily(),
                identifier.getModel(), identifier.getStepping(), identifier.getProcessorID(),
                identifier.isCpu64bit(), identifier.getVendorFreq());
    }

    public static List<GraphicsCard> graphics(List<GraphicsCard> cards) {
        String renderer = System.getProperty("bamboo.android.glRenderer", "").trim();
        if (!cards.isEmpty() || !known(renderer)) {
            return cards;
        }

        return Collections.singletonList(new AndroidGraphicsCard(renderer,
                System.getProperty("bamboo.android.glVendor", "unknown"),
                System.getProperty("bamboo.android.glVersion", "unknown")));
    }

    private static boolean known(String value) {
        return value != null && !value.trim().isEmpty() &&
                !"unknown".equalsIgnoreCase(value.trim());
    }

    private static final class AndroidGraphicsCard extends AbstractGraphicsCard {
        AndroidGraphicsCard(String renderer, String vendor, String version) {
            // Android GPUs share system memory. This API uses 0 for unknown dedicated VRAM.
            super(renderer, "unknown", known(vendor) ? vendor : "unknown",
                    known(version) ? version : "unknown", 0L);
        }
    }
}
