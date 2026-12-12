/* Licensed under the Apache License, Version 2.0. */
import com.fasterxml.jackson.databind.*;
import com.fasterxml.jackson.databind.node.*;
import java.nio.*;
import java.nio.file.*;
import java.util.*;
import org.apache.kafka.common.record.*;

/** Actual legacy decoders and magic0/1 compressed writers from Kafka 3.6.2. */
public class BuiltinDecoderLegacyOracle {
    public static void main(String[] args) throws Exception {
        ObjectMapper json=new ObjectMapper(); ArrayNode fixtures=json.createArrayNode();
        kafka.serializer.LongDecoder keyDecoder=new kafka.serializer.LongDecoder(new kafka.utils.VerifiableProperties());
        kafka.serializer.IntegerDecoder valueDecoder=new kafka.serializer.IntegerDecoder(new kafka.utils.VerifiableProperties());
        for (byte magic=0;magic<=1;magic++) {
            for (CompressionType codec:new CompressionType[]{CompressionType.NONE,CompressionType.GZIP,CompressionType.SNAPPY,CompressionType.LZ4}) {
                MemoryRecordsBuilder builder=MemoryRecords.builder(ByteBuffer.allocate(16384),magic,codec,TimestampType.CREATE_TIME,41L,9999L);
                ObjectNode fixture=fixtures.addObject(); fixture.put("name","magic"+magic+"-"+codec.name);
                fixture.put("key_decoder","kafka.serializer.LongDecoder"); fixture.put("value_decoder","kafka.serializer.IntegerDecoder");
                ArrayNode expected=fixture.putArray("expected");
                for (long number:new long[]{Long.MIN_VALUE,Long.MAX_VALUE,-123}) {
                    byte[] key=ByteBuffer.allocate(10).putLong(number).array();
                    byte[] value=ByteBuffer.allocate(7).putInt((int)number).array();
                    builder.append(new SimpleRecord(1234L,key,value));
                    expected.add("key: "+keyDecoder.fromBytes(key)+" payload: "+valueDecoder.fromBytes(value));
                }
                builder.append(new SimpleRecord(1235L,(byte[])null,(byte[])null)); expected.add("key: null payload: null");
                ByteBuffer buffer=builder.build().buffer(); byte[] bytes=new byte[buffer.remaining()]; buffer.get(bytes);
                fixture.put("bytes",Base64.getEncoder().encodeToString(bytes)); fixture.put("error",false);
            }
        }
        ObjectNode corpus=json.createObjectNode(); corpus.put("oracle","Kafka 3.6.2 actual kafka.serializer decoders and legacy MemoryRecords writer");
        corpus.set("fixtures",fixtures); json.writerWithDefaultPrettyPrinter().writeValue(Path.of(args[0]).toFile(),corpus);
        System.out.println("official magic0/1 builtin decoder cases: "+fixtures.size());
    }
}
