// Public MirrorMaker APIs provide the wire bytes and actual formatter output.
import com.fasterxml.jackson.databind.*;
import com.fasterxml.jackson.databind.node.*;
import java.io.*;
import java.lang.reflect.*;
import java.nio.file.*;
import java.security.MessageDigest;
import java.util.*;
import org.apache.kafka.clients.consumer.ConsumerRecord;
import org.apache.kafka.common.MessageFormatter;
import org.apache.kafka.common.TopicPartition;

public class MirrorFormatterOracle {
    static final ObjectMapper JSON=new ObjectMapper();
    static byte[] invoke(Object object,String name) throws Exception {
        Method method=object.getClass().getDeclaredMethod(name);method.setAccessible(true);
        return (byte[])method.invoke(object);
    }
    static Object construct(String name,Class<?>[] types,Object... values) throws Exception {
        Constructor<?> ctor=Class.forName("org.apache.kafka.connect.mirror."+name).getDeclaredConstructor(types);
        ctor.setAccessible(true);return ctor.newInstance(values);
    }
    static void capture(ArrayNode rows,String label,String kind,byte[] key,byte[] value) throws Exception {
        String name="org.apache.kafka.connect.mirror.formatters."+kind+"Formatter";
        ObjectNode row=rows.addObject();row.put("name",label);row.put("formatter",name);
        if(key==null)row.putNull("key");else row.put("key",Base64.getEncoder().encodeToString(key));
        if(value==null)row.putNull("value");else row.put("value",Base64.getEncoder().encodeToString(value));
        ByteArrayOutputStream out=new ByteArrayOutputStream();
        try(MessageFormatter formatter=(MessageFormatter)Class.forName(name).getDeclaredConstructor().newInstance();
                PrintStream stream=new PrintStream(out,true,"UTF-8")) {
            formatter.writeTo(new ConsumerRecord<>("oracle",0,7L,key,value),stream);row.put("error",false);
        }catch(RuntimeException failure){row.put("error",true);row.put("error_type",failure.getClass().getSimpleName());}
        row.put("stdout",Base64.getEncoder().encodeToString(out.toByteArray()));
    }
    public static void main(String[] args) throws Exception {
        ObjectNode result=JSON.createObjectNode();result.put("source_kind","official-executable-oracle");
        result.put("oracle","actual MirrorMaker record serializers and built-in formatters");
        ArrayNode rows=result.putArray("cases");
        for(String kind:List.of("Checkpoint","Heartbeat","OffsetSync")) {
            for(int index=0;index<3;index++) {
                String topic=index==1?"主題🙂":"topic";
                long first=index==2?Long.MIN_VALUE:11L,second=index==2?Long.MAX_VALUE:22L;
                Object object=switch(kind) {
                    case "Checkpoint" -> construct(kind,new Class<?>[]{String.class,TopicPartition.class,long.class,long.class,String.class},
                        index==1?"消費🙂":"group",new TopicPartition(topic,index-1),first,second,index==1?"行\nmetadata":"metadata");
                    case "Heartbeat" -> construct(kind,new Class<?>[]{String.class,String.class,long.class},index==1?"來源🙂":"source","target",first);
                    default -> construct(kind,new Class<?>[]{TopicPartition.class,long.class,long.class},new TopicPartition(topic,index-1),first,second);
                };
                byte[] key=invoke(object,"recordKey"),value=invoke(object,"recordValue");String label=kind+"-"+index;
                capture(rows,label,kind,key,value);capture(rows,label+"-null-key",kind,null,value);capture(rows,label+"-null-value",kind,key,null);
                for(int cut=0;cut<key.length;cut++)capture(rows,label+"-key-prefix-"+cut,kind,Arrays.copyOf(key,cut),value);
                for(int cut=0;cut<value.length;cut++)capture(rows,label+"-value-prefix-"+cut,kind,key,Arrays.copyOf(value,cut));
                capture(rows,label+"-trailing-key",kind,Arrays.copyOf(key,key.length+1),value);
                capture(rows,label+"-trailing-value",kind,key,Arrays.copyOf(value,value.length+1));
                if(!kind.equals("OffsetSync")) {byte[] unknown=value.clone();unknown[0]=127;unknown[1]=127;capture(rows,label+"-unknown-version",kind,key,unknown);}
                if(ByteBufferLength(key)>=3) {byte[] malformed=key.clone();malformed[2]=(byte)0xed;malformed[3]=(byte)0xa0;malformed[4]=(byte)0x80;capture(rows,label+"-surrogate-utf8",kind,malformed,value);}
            }
        }
        ObjectNode artifacts=result.putObject("oracle_artifacts");
        for(String name:List.of("org.apache.kafka.connect.mirror.Checkpoint","org.apache.kafka.connect.mirror.OffsetSync","org.apache.kafka.common.MessageFormatter")) {
            Path file=Path.of(Class.forName(name).getProtectionDomain().getCodeSource().getLocation().toURI());
            artifacts.put(file.getFileName().toString(),HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(Files.readAllBytes(file))));
        }
        JSON.writerWithDefaultPrettyPrinter().writeValue(Path.of(args[0]).toFile(),result);
        System.out.println("Generated "+rows.size()+" actual MirrorMaker formatter cases");
    }
    static int ByteBufferLength(byte[] key) {return java.nio.ByteBuffer.wrap(key).getShort();}
}
