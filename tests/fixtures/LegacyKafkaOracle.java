/* Licensed under the Apache License, Version 2.0. */
import java.nio.*;
import java.nio.file.*;
import org.apache.kafka.common.record.*;

/** Uses unmodified Kafka 3.6.2 (Kafka 4 no longer writes magic 0/1). */
public class LegacyKafkaOracle {
    public static void main(String[] args) throws Exception {
        Path root = Path.of(args[0]); Files.createDirectories(root);
        for (byte magic = 0; magic <= 1; magic++) {
            for (CompressionType compression : new CompressionType[] {CompressionType.NONE,CompressionType.GZIP,CompressionType.SNAPPY,CompressionType.LZ4}) {
                for (TimestampType timestamp : magic == 0 ? new TimestampType[] {TimestampType.CREATE_TIME} : new TimestampType[] {TimestampType.CREATE_TIME,TimestampType.LOG_APPEND_TIME}) {
                    MemoryRecordsBuilder builder = MemoryRecords.builder(ByteBuffer.allocate(16384),magic,compression,timestamp,41L,9999L);
                    builder.append(new SimpleRecord(1234L,"key-0".getBytes("UTF-8"),"value-0".getBytes("UTF-8")));
                    builder.append(new SimpleRecord(1235L,"key-1".getBytes("UTF-8"),null));
                    ByteBuffer buffer = builder.build().buffer();
                    byte[] bytes = new byte[buffer.remaining()]; buffer.get(bytes);
                    Files.write(root.resolve("magic"+magic+"-"+compression.name+"-"+timestamp.name()+".log"),bytes);
                }
            }
        }
    }
}
