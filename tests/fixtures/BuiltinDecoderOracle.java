/* Licensed under the Apache License, Version 2.0. */
import com.fasterxml.jackson.databind.*;
import com.fasterxml.jackson.databind.node.*;
import java.nio.*;
import java.nio.file.*;
import java.util.*;
import org.apache.kafka.common.compress.Compression;
import org.apache.kafka.common.record.internal.*;
import org.apache.kafka.tools.api.*;

/** Actual tools-api decoders and official compressed magic2 writers. */
public class BuiltinDecoderOracle {
    static final ObjectMapper JSON = new ObjectMapper();
    static final ArrayNode FIXTURES = JSON.createArrayNode();
    static byte[] intBytes(int value) { return ByteBuffer.allocate(4).putInt(value).array(); }
    static byte[] longBytes(long value) { return ByteBuffer.allocate(8).putLong(value).array(); }
    static Decoder<?> decoder(String name) {
        return switch (name) {
            case "IntegerDecoder" -> new IntegerDecoder();
            case "LongDecoder" -> new LongDecoder();
            case "DefaultDecoder" -> new DefaultDecoder();
            default -> new StringDecoder();
        };
    }
    static String display(Decoder<?> decoder,byte[] bytes) {
        if (bytes == null) return "null";
        Object value=decoder.fromBytes(bytes);
        return value instanceof byte[] raw ? Arrays.toString(raw) : value.toString();
    }
    static void add(String name,String keyClass,String valueClass,byte[] key,byte[] value,CompressionType type) {
        ObjectNode fixture=FIXTURES.addObject(); fixture.put("name",name+"-"+type.name);
        fixture.put("key_decoder","org.apache.kafka.tools.api."+keyClass);
        fixture.put("value_decoder","org.apache.kafka.tools.api."+valueClass);
        try {
            fixture.putArray("expected").add("key: "+display(decoder(keyClass),key)+" payload: "+display(decoder(valueClass),value));
            fixture.put("error",false);
        } catch (BufferUnderflowException error) { fixture.put("error",true); fixture.remove("expected"); }
        ByteBuffer buffer=MemoryRecords.withRecords(Compression.of(type).build(),new SimpleRecord(1234L,key,value)).buffer();
        byte[] bytes=new byte[buffer.remaining()]; buffer.get(bytes);
        fixture.put("bytes",Base64.getEncoder().encodeToString(bytes));
        fixture.put("raw_array",keyClass.equals("DefaultDecoder") || valueClass.equals("DefaultDecoder"));
    }
    public static void main(String[] args) throws Exception {
        for (CompressionType codec:CompressionType.values()) {
            add("int-extremes","IntegerDecoder","IntegerDecoder",intBytes(Integer.MIN_VALUE),intBytes(Integer.MAX_VALUE),codec);
            add("long-extremes","LongDecoder","LongDecoder",longBytes(Long.MIN_VALUE),longBytes(Long.MAX_VALUE),codec);
            add("mixed","IntegerDecoder","LongDecoder",intBytes(-17),longBytes(1234567890123L),codec);
            add("trailing","LongDecoder","IntegerDecoder",Arrays.copyOf(longBytes(-99),11),Arrays.copyOf(intBytes(-77),9),codec);
            add("null","LongDecoder","IntegerDecoder",null,null,codec);
            add("null-key","IntegerDecoder","LongDecoder",null,longBytes(99),codec);
            add("null-value","LongDecoder","StringDecoder",longBytes(-99),null,codec);
            add("short-key","IntegerDecoder","StringDecoder",new byte[3],"value".getBytes(java.nio.charset.StandardCharsets.UTF_8),codec);
            add("short-value","StringDecoder","LongDecoder","key".getBytes(java.nio.charset.StandardCharsets.UTF_8),new byte[7],codec);
            add("empty-numeric","LongDecoder","IntegerDecoder",new byte[0],new byte[0],codec);
            add("raw","DefaultDecoder","DefaultDecoder",new byte[]{0,127,(byte)128,(byte)255},new byte[0],codec);
            add("utf8","StringDecoder","StringDecoder","中文😀".getBytes(java.nio.charset.StandardCharsets.UTF_8),new byte[]{(byte)0xff},codec);
        }
        byte[][] invalid={
            {(byte)0xed,(byte)0xa0,(byte)0x80}, {(byte)0xed,(byte)0xa0}, {(byte)0xed,(byte)0xa0,65},
            {(byte)0xe0,(byte)0x80,(byte)0x80}, {(byte)0xf4,(byte)0x90,(byte)0x80,(byte)0x80},
            {(byte)0xf0,(byte)0x9f}, {(byte)0xc0,(byte)0xaf}, {(byte)0xe2,(byte)0x82}, {},
        };
        for (int i=0;i<invalid.length;i++) add("utf8-malformed-"+i,"StringDecoder","StringDecoder",invalid[i],invalid[i],CompressionType.NONE);
        ObjectNode corpus=JSON.createObjectNode(); corpus.put("oracle","Kafka 4.3.1 actual tools-api Decoder implementations and MemoryRecords writer");
        corpus.set("fixtures",FIXTURES);
        JSON.writerWithDefaultPrettyPrinter().writeValue(Path.of(args[0]).toFile(),corpus);
        System.out.println("official magic2 builtin decoder cases: "+FIXTURES.size());
    }
}
