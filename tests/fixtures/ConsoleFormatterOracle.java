/* Test-only public Kafka formatter oracle. Apache Kafka data fixtures retain
 * their source notice in NOTICE.offline; no JVM is invoked by the product. */
import com.fasterxml.jackson.databind.*;
import com.fasterxml.jackson.databind.node.*;
import java.io.*;
import java.nio.*;
import java.nio.file.*;
import java.util.*;
import java.security.MessageDigest;
import org.apache.kafka.clients.consumer.ConsumerRecord;
import org.apache.kafka.common.MessageFormatter;
import org.apache.kafka.common.record.internal.MemoryRecords;

public class ConsoleFormatterOracle {
    static final ObjectMapper JSON = new ObjectMapper();
    static byte[] bytes(ByteBuffer buffer) {
        if(buffer==null) return null;
        ByteBuffer copy=buffer.duplicate(); byte[] result=new byte[copy.remaining()]; copy.get(result); return result;
    }
    static MessageFormatter formatter(String name) throws Exception {
        var constructor=Class.forName(name).getDeclaredConstructor();
        constructor.setAccessible(true);
        return (MessageFormatter)constructor.newInstance();
    }
    static void capture(ArrayNode cases,String label,String name,byte[] key,byte[] value) throws Exception {
        ObjectNode row=cases.addObject(); row.put("name",label); row.put("formatter",name);
        if(key==null) row.putNull("key"); else row.put("key",Base64.getEncoder().encodeToString(key));
        if(value==null) row.putNull("value"); else row.put("value",Base64.getEncoder().encodeToString(value));
        ByteArrayOutputStream output=new ByteArrayOutputStream();
        try(MessageFormatter writer=formatter(name); PrintStream stream=new PrintStream(output,true,"UTF-8")) {
            writer.configure(Map.of());
            writer.writeTo(new ConsumerRecord<>("oracle",0,7L,key,value),stream);
            row.put("error",false);
        } catch(RuntimeException failure) {
            row.put("error",true); row.put("error_type",failure.getClass().getSimpleName());
        }
        row.put("stdout",Base64.getEncoder().encodeToString(output.toByteArray()));
    }
    public static void main(String[] args) throws Exception {
        JsonNode corpus=JSON.readTree(Path.of(args[0]).toFile()); ArrayNode cases=JSON.createArrayNode();
        Map<String,List<String>> formats=Map.of(
            "offsets",List.of("org.apache.kafka.tools.consumer.OffsetsMessageFormatter","org.apache.kafka.tools.consumer.GroupMetadataMessageFormatter","org.apache.kafka.tools.consumer.ShareGroupMessageFormatter"),
            "transaction",List.of("org.apache.kafka.tools.consumer.TransactionLogMessageFormatter"),
            "share",List.of("org.apache.kafka.tools.consumer.group.share.ShareGroupStateMessageFormatter"));
        for(JsonNode source:corpus.path("fixtures")) {
            List<String> classes=formats.get(source.path("group").asText()); if(classes==null) continue;
            for(String variant:List.of("normal","tombstone")) {
                if(!source.has(variant)) continue;
                var record=MemoryRecords.readableRecords(ByteBuffer.wrap(Base64.getDecoder().decode(source.path(variant).asText()))).records().iterator().next();
                byte[] key=bytes(record.key()),value=bytes(record.value());
                for(String name:classes) {
                    String label=source.path("name").asText()+"-v"+source.path("version").asInt()+"-"+variant;
                    capture(cases,label,name,key,value);
                    if(variant.equals("normal")) {
                        capture(cases,label+"-null-key",name,null,value);
                        capture(cases,label+"-unknown-key",name,new byte[]{127,127,0},value);
                        capture(cases,label+"-short-key",name,new byte[]{0},value);
                        if(key!=null) {
                            capture(cases,label+"-trailing-key",name,Arrays.copyOf(key,key.length+1),value);
                            if(key.length>=7 && ByteBuffer.wrap(key,2,2).getShort()>=3) {
                                byte[] malformed=key.clone(); malformed[4]=(byte)0xed;malformed[5]=(byte)0xa0;malformed[6]=(byte)0x80;
                                capture(cases,label+"-surrogate-utf8-key",name,malformed,value);
                            }
                        }
                        capture(cases,label+"-short-value",name,key,new byte[]{0});
                        capture(cases,label+"-unknown-value-version",name,key,new byte[]{127,127});
                        if(value!=null) capture(cases,label+"-trailing-value",name,key,Arrays.copyOf(value,value.length+1));
                    }
                }
            }
        }
        ObjectNode result=JSON.createObjectNode(); result.put("oracle","actual Kafka 4.4 built-in MessageFormatter.writeTo");
        result.put("source_kind","official-executable-oracle"); result.set("cases",cases);
        ObjectNode artifacts=result.putObject("oracle_artifacts");
        for(String type:List.of("org.apache.kafka.common.MessageFormatter","org.apache.kafka.tools.consumer.OffsetsMessageFormatter",
                "org.apache.kafka.coordinator.group.GroupCoordinatorRecordSerde","org.apache.kafka.coordinator.transaction.TransactionCoordinatorRecordSerde",
                "org.apache.kafka.coordinator.share.ShareCoordinatorRecordSerde")) {
            Path file=Path.of(Class.forName(type).getProtectionDomain().getCodeSource().getLocation().toURI());
            artifacts.put(file.getFileName().toString(),HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(Files.readAllBytes(file))));
        }
        JSON.writerWithDefaultPrettyPrinter().writeValue(Path.of(args[1]).toFile(),result);
        System.out.println("Generated "+cases.size()+" real formatter cases");
    }
}
