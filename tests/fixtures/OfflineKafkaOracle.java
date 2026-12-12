/* Licensed under the Apache License, Version 2.0. */
import java.nio.file.*;
import java.nio.*;
import org.apache.kafka.metadata.bootstrap.BootstrapDirectory;
import org.apache.kafka.metadata.bootstrap.BootstrapMetadata;
import org.apache.kafka.metadata.util.BatchFileWriter;
import org.apache.kafka.server.common.ApiMessageAndVersion;
import org.apache.kafka.common.metadata.FeatureLevelRecord;
import org.apache.kafka.common.compress.Compression;
import org.apache.kafka.common.record.internal.MemoryRecords;
import org.apache.kafka.common.record.internal.SimpleRecord;
import org.apache.kafka.common.protocol.MessageUtil;
import org.apache.kafka.coordinator.group.generated.OffsetCommitKey;
import org.apache.kafka.coordinator.group.generated.OffsetCommitValue;
import org.apache.kafka.coordinator.transaction.generated.TransactionLogKey;
import org.apache.kafka.coordinator.transaction.generated.TransactionLogValue;
import org.apache.kafka.coordinator.share.generated.ShareSnapshotKey;
import org.apache.kafka.coordinator.share.generated.ShareSnapshotValue;
import org.apache.kafka.common.Uuid;
import org.apache.kafka.server.log.remote.metadata.storage.generated.RemotePartitionDeleteMetadataRecord;
import org.apache.kafka.common.protocol.ByteBufferAccessor;
import org.apache.kafka.common.protocol.ObjectSerializationCache;
import org.apache.kafka.storage.internals.log.ProducerStateManager;
import org.apache.kafka.storage.internals.log.ProducerStateEntry;
import org.apache.kafka.common.record.internal.EndTransactionMarker;
import org.apache.kafka.common.record.internal.ControlRecordType;

/** Runs entirely against the unmodified Kafka 4.3.1 jars, never the Rust codec. */
public class OfflineKafkaOracle {
    static void write(Path path, byte[] key, byte[] value, Compression compression) throws Exception {
        ByteBuffer buffer = MemoryRecords.withRecords(compression, new SimpleRecord(1234L,key,value)).buffer();
        byte[] bytes = new byte[buffer.remaining()]; buffer.get(bytes); Files.write(path,bytes);
    }
    public static void main(String[] args) throws Exception {
        if (args[0].equals("read")) {
            BootstrapMetadata metadata = new BootstrapDirectory(args[1]).read();
            for (ApiMessageAndVersion record : metadata.records()) System.out.println(record);
            return;
        }
        Path root = Path.of(args[1]); Files.createDirectories(root);
        Files.deleteIfExists(root.resolve("cluster.log"));
        try (BatchFileWriter writer = BatchFileWriter.open(root.resolve("cluster.log"))) {
            writer.append(new ApiMessageAndVersion(new FeatureLevelRecord().setName("metadata.version").setFeatureLevel((short)25),(short)0));
        }
        OffsetCommitKey offsetKey = new OffsetCommitKey().setGroup("oracle-group").setTopic("oracle-topic").setPartition(3);
        OffsetCommitValue offsetValue = new OffsetCommitValue().setOffset(42L).setLeaderEpoch(7).setMetadata("oracle").setCommitTimestamp(1234L);
        for (short version = 0; version <= 4; version++) {
            write(root.resolve("offsets-v"+version+".log"),MessageUtil.toVersionPrefixedBytes((short)1,offsetKey),MessageUtil.toVersionPrefixedBytes(version,offsetValue),Compression.NONE);
        }
        write(root.resolve("offsets-gzip.log"),MessageUtil.toVersionPrefixedBytes((short)1,offsetKey),MessageUtil.toVersionPrefixedBytes((short)3,offsetValue),Compression.gzip().build());
        write(root.resolve("offsets-snappy.log"),MessageUtil.toVersionPrefixedBytes((short)1,offsetKey),MessageUtil.toVersionPrefixedBytes((short)3,offsetValue),Compression.snappy().build());
        write(root.resolve("offsets-lz4.log"),MessageUtil.toVersionPrefixedBytes((short)1,offsetKey),MessageUtil.toVersionPrefixedBytes((short)3,offsetValue),Compression.lz4().build());
        write(root.resolve("offsets-zstd.log"),MessageUtil.toVersionPrefixedBytes((short)1,offsetKey),MessageUtil.toVersionPrefixedBytes((short)3,offsetValue),Compression.zstd().build());
        write(root.resolve("offsets-tombstone.log"),MessageUtil.toVersionPrefixedBytes((short)1,offsetKey),null,Compression.NONE);
        TransactionLogKey txnKey = new TransactionLogKey().setTransactionalId("oracle-txn");
        TransactionLogValue txnValue = new TransactionLogValue().setProducerId(99L).setProducerEpoch((short)2).setTransactionTimeoutMs(60000).setTransactionStatus((byte)0).setTransactionLastUpdateTimestampMs(1234L).setTransactionStartTimestampMs(-1L);
        write(root.resolve("transaction.log"),MessageUtil.toVersionPrefixedBytes((short)0,txnKey),MessageUtil.toVersionPrefixedBytes((short)0,txnValue),Compression.NONE);
        txnValue.setPreviousProducerId(88L).setNextProducerId(100L);
        write(root.resolve("transaction-v1.log"),MessageUtil.toVersionPrefixedBytes((short)0,txnKey),MessageUtil.toVersionPrefixedBytes((short)1,txnValue),Compression.NONE);
        ShareSnapshotKey shareKey = new ShareSnapshotKey().setGroupId("oracle-share").setTopicId(new Uuid(1,2)).setPartition(4);
        ShareSnapshotValue shareValue = new ShareSnapshotValue().setSnapshotEpoch(7).setStateEpoch(8).setLeaderEpoch(9).setStartOffset(42L);
        write(root.resolve("share.log"),MessageUtil.toVersionPrefixedBytes((short)0,shareKey),MessageUtil.toVersionPrefixedBytes((short)0,shareValue),Compression.NONE);
        RemotePartitionDeleteMetadataRecord remote = new RemotePartitionDeleteMetadataRecord()
            .setTopicIdPartition(new RemotePartitionDeleteMetadataRecord.TopicIdPartitionEntry().setId(new Uuid(1,2)).setName("oracle-topic").setPartition(3))
            .setBrokerId(7).setEventTimestampMs(1234L).setRemotePartitionDeleteState((byte)0);
        ByteBuffer remoteBuffer = ByteBuffer.allocate(1024);
        remoteBuffer.put((byte)1).put((byte)remote.apiKey()).put((byte)0);
        ObjectSerializationCache cache = new ObjectSerializationCache();
        remote.size(cache,(short)0);
        remote.write(new ByteBufferAccessor(remoteBuffer),cache,(short)0);
        write(root.resolve("remote.log"),null,java.util.Arrays.copyOf(remoteBuffer.array(),remoteBuffer.position()),Compression.NONE);
        ProducerStateManager.writeSnapshot(root.resolve("00000000000000000000.snapshot").toFile(),java.util.Map.of(99L,new ProducerStateEntry(99L,(short)3,7,1234L,java.util.OptionalLong.of(42L))),false);
        ByteBuffer marker = MemoryRecords.withEndTransactionMarker(99L,(short)3,new EndTransactionMarker(ControlRecordType.COMMIT,7)).buffer();
        byte[] markerBytes = new byte[marker.remaining()]; marker.get(markerBytes); Files.write(root.resolve("control.log"),markerBytes);
        System.out.println(offsetKey); System.out.println(offsetValue); System.out.println(txnKey); System.out.println(txnValue); System.out.println(shareKey); System.out.println(shareValue);
    }
}
