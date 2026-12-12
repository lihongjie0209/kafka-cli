// Public JDK Charset API fact generator. No JDK implementation is copied.
// SPDX-License-Identifier: Apache-2.0
import java.nio.*;
import java.nio.charset.*;
import java.util.*;

public class GenerateJdkCharsets {
    static String quoted(String value) {
        var result = new StringBuilder("\"");
        for (char ch : value.toCharArray()) {
            if (ch == '\\' || ch == '"') result.append('\\');
            result.append(ch);
        }
        return result.append('"').toString();
    }
    public static void main(String[] args) {
        System.out.println("{\"generator\":\"GenerateJdkCharsets.java\",\"java\":" + quoted(System.getProperty("java.runtime.version")) + ",\"charsets\":[");
        boolean first = true;
        for (Charset charset : Charset.availableCharsets().values()) {
            if (!first) System.out.println(",");
            first = false;
            String name = charset.name();
            String kind = "multibyte";
            try {
                if (charset.newEncoder().maxBytesPerChar() == 1 && charset.newDecoder().maxCharsPerByte() == 1) kind = "single_byte";
            } catch (UnsupportedOperationException noEncoder) { /* decode-only built-ins */ }
            if (name.toUpperCase(Locale.ROOT).contains("UTF-32")) kind = "utf32";
            else if (name.equals("CESU-8")) kind = "cesu8";
            else if (name.startsWith("UTF-") || name.equals("x-UTF-16LE-BOM")) kind = "unicode";
            else if (name.toLowerCase(Locale.ROOT).contains("2022") || name.matches("x-windows-5022[01]") || name.matches("x-IBM(930|933|935|937|939|1364)")) kind = "stateful";
            else if (name.equals("x-ISCII91")) kind = "iscii";
            else if (name.equals("x-JISAutoDetect")) kind = "autodetect";
            var aliases = new StringJoiner(",");
            for (String alias : new TreeSet<>(charset.aliases())) aliases.add(quoted(alias));
            var mapping = new StringBuilder();
            if (kind.equals("single_byte")) {
                for (int value = 0; value < 256; value++) {
                    String text = new String(new byte[]{(byte)value}, charset);
                    if (text.length() != 1) throw new IllegalStateException(name + ": not a one-unit single-byte decoder");
                    mapping.append(String.format(Locale.ROOT,"%04X", (int)text.charAt(0)));
                }
            }
            System.out.print("{\"name\":" + quoted(name) + ",\"aliases\":[" + aliases + "],\"kind\":" + quoted(kind) + ",\"single_byte\":" + quoted(mapping.toString()) + "}");
        }
        System.out.println("\n]}");
    }
}
