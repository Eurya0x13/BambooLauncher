package org.json;

import java.util.regex.Matcher;
import java.util.regex.Pattern;

// Only the flat, unescaped strings returned by FakeContext are needed on the host.
public class JSONObject {
    private final String source;

    public JSONObject(String source) {
        this.source = source;
    }

    public String optString(String key) {
        String field = Pattern.quote(quote(key)) + "\\s*:\\s*\"([^\"]*)\"";
        Matcher match = Pattern.compile(field).matcher(source);
        return match.find() ? match.group(1) : "";
    }

    public static String quote(String value) {
        return "\"" + value + "\"";
    }
}
