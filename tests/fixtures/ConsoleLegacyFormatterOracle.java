// Test-only executable Kafka 3.6 formatter oracle, independent of native rendering.
import com.fasterxml.jackson.databind.*;
import com.fasterxml.jackson.databind.node.*;
import java.io.*;
import java.nio.file.*;
import java.security.MessageDigest;
import java.util.*;
import org.apache.kafka.clients.consumer.ConsumerRecord;
import org.apache.kafka.common.MessageFormatter;

public class ConsoleLegacyFormatterOracle {
    public static void main(String[] args) throws Exception {
        ObjectMapper mapper=new ObjectMapper(); JsonNode source=mapper.readTree(Path.of(args[0]).toFile());
        Map<String,String> names=Map.of(
            "org.apache.kafka.tools.consumer.OffsetsMessageFormatter","kafka.coordinator.group.GroupMetadataManager$OffsetsMessageFormatter",
            "org.apache.kafka.tools.consumer.GroupMetadataMessageFormatter","kafka.coordinator.group.GroupMetadataManager$GroupMetadataMessageFormatter",
            "org.apache.kafka.tools.consumer.TransactionLogMessageFormatter","kafka.coordinator.transaction.TransactionLog$TransactionLogMessageFormatter");
        ObjectNode result=mapper.createObjectNode(); result.put("oracle","actual Kafka 3.6.2 built-in MessageFormatter.writeTo");
        result.put("source_kind","official-executable-oracle"); ArrayNode cases=result.putArray("cases");
        for(JsonNode item:source.path("cases")) {
            String name=names.get(item.path("formatter").asText()); if(name==null) continue;
            ObjectNode row=cases.addObject();row.put("name",item.path("name").asText());row.put("formatter",name);
            row.set("key",item.path("key"));row.set("value",item.path("value"));
            byte[] key=item.path("key").isNull()?null:Base64.getDecoder().decode(item.path("key").asText());
            byte[] value=item.path("value").isNull()?null:Base64.getDecoder().decode(item.path("value").asText());
            ByteArrayOutputStream output=new ByteArrayOutputStream();
            try(MessageFormatter writer=(MessageFormatter)Class.forName(name).getDeclaredConstructor().newInstance();
                    PrintStream stream=new PrintStream(output,true,"UTF-8")) {
                writer.configure(Map.of());writer.writeTo(new ConsumerRecord<>("oracle",0,7L,key,value),stream);row.put("error",false);
            } catch(RuntimeException failure) { row.put("error",true);row.put("error_type",failure.getClass().getSimpleName()); }
            row.put("stdout",Base64.getEncoder().encodeToString(output.toByteArray()));
        }
        ObjectNode artifacts=result.putObject("oracle_artifacts");
        for(String name:List.of("org.apache.kafka.common.MessageFormatter",names.values().iterator().next())) {
            Path file=Path.of(Class.forName(name).getProtectionDomain().getCodeSource().getLocation().toURI());
            artifacts.put(file.getFileName().toString(),HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(Files.readAllBytes(file))));
        }
        mapper.writerWithDefaultPrettyPrinter().writeValue(Path.of(args[1]).toFile(),result);
        System.out.println("Generated "+cases.size()+" real Kafka 3.6 formatter cases");
    }
}
