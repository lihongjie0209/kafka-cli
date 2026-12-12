// Test-only official remote metadata domain/serde/formatter executable oracle.
import com.fasterxml.jackson.databind.*;
import com.fasterxml.jackson.databind.node.*;
import java.io.*;
import java.nio.*;
import java.nio.file.*;
import java.security.MessageDigest;
import java.util.*;
import org.apache.kafka.clients.consumer.ConsumerRecord;
import org.apache.kafka.common.*;
import org.apache.kafka.common.record.internal.MemoryRecords;
import org.apache.kafka.server.log.remote.storage.*;
import org.apache.kafka.server.log.remote.metadata.storage.*;
import org.apache.kafka.server.log.remote.metadata.storage.serialization.RemoteLogMetadataSerde;

public class RemoteFormatterOracle {
    static final ObjectMapper JSON=new ObjectMapper();
    static final String NAME="org.apache.kafka.server.log.remote.metadata.storage.serialization.RemoteLogMetadataSerde$RemoteLogMetadataFormatter";
    static void capture(ArrayNode rows,String label,byte[] value) throws Exception {
        ObjectNode row=rows.addObject();row.put("name",label);row.put("formatter",NAME);row.putNull("key");
        if(value==null)row.putNull("value");else row.put("value",Base64.getEncoder().encodeToString(value));
        ByteArrayOutputStream out=new ByteArrayOutputStream();
        try(MessageFormatter formatter=new RemoteLogMetadataSerde.RemoteLogMetadataFormatter();PrintStream stream=new PrintStream(out,true,"UTF-8")) {
            formatter.writeTo(new ConsumerRecord<>("oracle",0,7L,null,value),stream);row.put("error",false);
        }catch(RuntimeException failure){row.put("error",true);row.put("error_type",failure.getClass().getSimpleName());}
        row.put("stdout",Base64.getEncoder().encodeToString(out.toByteArray()));
    }
    static void variants(ArrayNode rows,String label,byte[] value) throws Exception {
        capture(rows,label,value);capture(rows,label+"-null",null);
        for(int cut=0;cut<value.length;cut++)capture(rows,label+"-prefix-"+cut,Arrays.copyOf(value,cut));
        capture(rows,label+"-trailing",Arrays.copyOf(value,value.length+1));
        byte[] frame=value.clone();frame[0]=127;capture(rows,label+"-bad-frame",frame);
        for(int i=0;i+2<value.length;i++) if(value[i]==(byte)0xe4 && value[i+1]==(byte)0xb8 && value[i+2]==(byte)0xbb) {
            byte[] malformed=value.clone();malformed[i]=(byte)0xed;malformed[i+1]=(byte)0xa0;malformed[i+2]=(byte)0x80;
            capture(rows,label+"-surrogate-utf8",malformed);break;
        }
    }
    public static void main(String[] args) throws Exception {
        ObjectNode result=JSON.createObjectNode();result.put("source_kind","official-executable-oracle");
        result.put("oracle","actual remote metadata serde/domain formatter");ArrayNode rows=result.putArray("cases");
        RemoteLogMetadataSerde serde=new RemoteLogMetadataSerde();
        RemoteLogSegmentId id=new RemoteLogSegmentId(new TopicIdPartition(new Uuid(1L,2L),new TopicPartition("主題🙂",2)),new Uuid(3L,4L));
        for(boolean custom:List.of(false,true)) {
            Optional<RemoteLogSegmentMetadata.CustomMetadata> metadata=custom?Optional.of(new RemoteLogSegmentMetadata.CustomMetadata(new byte[]{0,1,(byte)128,(byte)255})):Optional.empty();
            for(RemoteLogSegmentState state:RemoteLogSegmentState.values()) {
                String label=state.name()+"-"+custom;
                RemoteLogSegmentMetadata segment=new RemoteLogSegmentMetadata(id,0L,7L,Long.MIN_VALUE,7,1234L,1024,metadata,state,Map.of(9,3L,7,0L),true);
                variants(rows,"segment-"+label,serde.serialize(segment));
                variants(rows,"update-"+label,serde.serialize(new RemoteLogSegmentMetadataUpdate(id,1234L,metadata,state,7)));
                variants(rows,"snapshot-"+label,serde.serialize(RemoteLogSegmentMetadataSnapshot.create(segment)));
            }
        }
        for(RemotePartitionDeleteState state:RemotePartitionDeleteState.values())
            variants(rows,"partition-"+state.name(),serde.serialize(new RemotePartitionDeleteMetadata(id.topicIdPartition(),state,1234L,7)));
        JsonNode corpus=JSON.readTree(Path.of(args[0]).toFile());
        for(JsonNode fixture:corpus.path("fixtures")) if(fixture.path("group").asText().equals("remote")) {
            var record=MemoryRecords.readableRecords(ByteBuffer.wrap(Base64.getDecoder().decode(fixture.path("normal").asText()))).records().iterator().next();
            ByteBuffer buffer=record.value();byte[] value=new byte[buffer.remaining()];buffer.get(value);
            capture(rows,"generated-"+fixture.path("name").asText(),value);
        }
        ObjectNode artifacts=result.putObject("oracle_artifacts");
        for(String name:List.of(NAME,"org.apache.kafka.common.MessageFormatter")) {
            Path file=Path.of(Class.forName(name).getProtectionDomain().getCodeSource().getLocation().toURI());
            artifacts.put(file.getFileName().toString(),HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(Files.readAllBytes(file))));
        }
        JSON.writerWithDefaultPrettyPrinter().writeValue(Path.of(args[1]).toFile(),result);
        System.out.println("Generated "+rows.size()+" actual remote metadata formatter cases");
    }
}
