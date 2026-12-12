// Independent test oracle. Production never invokes this class or a JVM.
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Base64;
import java.util.HashMap;
import org.apache.kafka.common.serialization.Deserializer;

public class ConsoleDeserializerOracle {
    public static void main(String[] args) throws Exception {
        BufferedReader reader = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        String line;
        while ((line = reader.readLine()) != null) {
            try {
                String[] fields = line.split("\t", -1);
                Deserializer<?> decoder = (Deserializer<?>) Class.forName(
                    "org.apache.kafka.common.serialization." + fields[0]).getDeclaredConstructor().newInstance();
                HashMap<String, Object> config = new HashMap<>();
                config.put("deserializer.encoding", fields[1]);
                if (fields[0].equals("ListDeserializer")) {
                    config.put("default.list.value.serde.type", "java.util.ArrayList");
                    config.put("default.list.value.serde.inner", "org.apache.kafka.common.serialization.Serdes$" + fields[4] + "Serde");
                }
                decoder.configure(config, false);
                byte[] input = Base64.getDecoder().decode(fields[2]);
                if (fields[3].equals("null")) input = "null".getBytes(StandardCharsets.UTF_8);
                Object value = decoder.deserialize("oracle", input);
                // A JVM identity hash has no cross-process value. Normalize only
                // byte[] identity strings, not any business value or error.
                String text = value instanceof byte[] ? Arrays.toString((byte[]) value) : value.toString();
                System.out.println(Base64.getEncoder().encodeToString(text.getBytes(StandardCharsets.UTF_8)));
                decoder.close();
            } catch (Exception error) {
                System.out.println("ERROR");
            }
        }
    }
}
