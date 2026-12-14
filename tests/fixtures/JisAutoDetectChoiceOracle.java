// Public CharsetDecoder oracle only; no JDK internal implementation access.
// SPDX-License-Identifier: Apache-2.0
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.ByteBuffer;
import java.nio.charset.Charset;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;
import java.util.Base64;

public class JisAutoDetectChoiceOracle {
    private static String units(String value) {
        var result = new StringBuilder();
        for (int index = 0; index < value.length(); index++) {
            result.append(String.format(java.util.Locale.ROOT, "%04x", (int) value.charAt(index)));
        }
        return result.toString();
    }
    public static void main(String[] args) throws Exception {
        if (args.length == 1 && args[0].equals("--metadata")) {
            for (String key : new String[]{"os.name", "os.arch", "java.version", "java.runtime.version", "java.vendor"}) {
                System.out.println(key + "=" + System.getProperty(key));
            }
            return;
        }
        var input = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String line; (line = input.readLine()) != null;) {
            byte[] bytes = Base64.getDecoder().decode(line);
            var decoder = Charset.forName("x-JISAutoDetect").newDecoder()
                .onMalformedInput(CodingErrorAction.REPLACE)
                .onUnmappableCharacter(CodingErrorAction.REPLACE);
            String value = decoder.decode(ByteBuffer.wrap(bytes)).toString();
            String detected = decoder.isCharsetDetected() ? decoder.detectedCharset().name() : "none";
            System.out.println(detected + "\t" + units(value)
                + "\t" + units(new String(bytes, Charset.forName("Shift_JIS")))
                + "\t" + units(new String(bytes, Charset.forName("windows-31j"))));
        }
    }
}
