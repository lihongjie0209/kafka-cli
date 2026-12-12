// Actual Kafka LineMessageReader oracle; test-only, no runtime JVM dependency.
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import org.apache.kafka.tools.LineMessageReader;

public class JavaHeaderUtf16Oracle {
    static String decode(String value) {
        return new String(Base64.getDecoder().decode(value), StandardCharsets.UTF_8);
    }
    static String encode(byte[] value) {
        return Base64.getEncoder().encodeToString(value);
    }
    public static void main(String[] args) throws Exception {
        var input = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String line; (line = input.readLine()) != null;) {
            String[] fields = line.split("\t", -1);
            Map<String, Object> properties = new HashMap<>();
            properties.put("topic", "utf16-oracle");
            properties.put("parse.headers", "true");
            properties.put("headers.separator", decode(fields[0]));
            properties.put("headers.key.separator", decode(fields[2]));
            properties.put("ignore.error", fields[4]);
            if (!fields[3].equals("-")) properties.put("null.marker", decode(fields[3]));
            try (var reader = new LineMessageReader()) {
                reader.configure(properties);
                var records = reader.readRecords(new ByteArrayInputStream((decode(fields[1]) + "\tbody\n").getBytes(StandardCharsets.UTF_8)));
                var record = records.next();
                var result = new StringJoiner("|");
                for (var header : record.headers()) {
                    result.add(encode(header.key().getBytes(StandardCharsets.UTF_8)) + ":" + (header.value() == null ? "-" : encode(header.value())));
                }
                System.out.println(result);
            } catch (Exception failure) {
                System.out.println("ERROR");
            }
        }
    }
}
