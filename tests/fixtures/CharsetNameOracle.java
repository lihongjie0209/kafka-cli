// Actual Kafka public API oracle. Names are base64-framed, including whitespace.
// SPDX-License-Identifier: Apache-2.0
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import org.apache.kafka.common.serialization.StringDeserializer;

public class CharsetNameOracle {
    public static void main(String[] args) throws Exception {
        var input = new BufferedReader(new InputStreamReader(System.in,StandardCharsets.UTF_8));
        for (String line; (line=input.readLine())!=null;) {
            String name=new String(Base64.getDecoder().decode(line),StandardCharsets.UTF_8);
            try (var decoder=new StringDeserializer()) {
                decoder.configure(Map.of("deserializer.encoding",name),false);
                String value=decoder.deserialize("oracle",new byte[]{65});
                System.out.println(Base64.getEncoder().encodeToString(value.getBytes(StandardCharsets.UTF_8)));
            } catch (Exception error) { System.out.println("ERROR"); }
        }
    }
}
