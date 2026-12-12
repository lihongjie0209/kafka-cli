/* Licensed under the Apache License, Version 2.0. */
import java.nio.file.Path;
import java.util.List;
import org.apache.kafka.common.Uuid;
import org.apache.kafka.common.metadata.*;
import org.apache.kafka.common.protocol.ApiMessage;
import org.apache.kafka.metadata.util.BatchFileWriter;
import org.apache.kafka.server.common.ApiMessageAndVersion;

/** Official generated records and BatchFileWriter, not hand-encoded Rust bytes. */
public class MetadataShellFixtures {
    static boolean batchBoundaries;
    static void append(BatchFileWriter writer, ApiMessage message) throws Exception {
        writer.append(new ApiMessageAndVersion(message, message.highestSupportedVersion()));
        if (batchBoundaries && (message instanceof AbortTransactionRecord || message instanceof EndTransactionRecord)) {
            // Test-only access to force real Kafka batch boundaries; no Rust
            // codec participates in generation or in the official shell oracle.
            var field = BatchFileWriter.class.getDeclaredField("batchAccumulator");
            field.setAccessible(true);
            Object accumulator = field.get(writer);
            accumulator.getClass().getMethod("forceDrain").invoke(accumulator);
        }
    }
    public static void main(String[] args) throws Exception {
        batchBoundaries = args.length > 1 && args[1].equals("--batch-boundaries");
        Uuid topic = new Uuid(1, 2), directory = new Uuid(3, 4), acl = new Uuid(5, 6);
        try (var writer = BatchFileWriter.open(Path.of(args[0]))) {
            append(writer, new FeatureLevelRecord().setName("metadata.version").setFeatureLevel((short)33));
            append(writer, new FeatureLevelRecord().setName("group.version").setFeatureLevel((short)1));
            append(writer, new RegisterBrokerRecord().setBrokerId(7).setBrokerEpoch(9).setIncarnationId(new Uuid(7, 8))
                .setEndPoints(new RegisterBrokerRecord.BrokerEndpointCollection(List.of(new RegisterBrokerRecord.BrokerEndpoint().setName("PLAINTEXT").setHost("localhost").setPort(9092).setSecurityProtocol((short)0)).iterator()))
                .setFeatures(new RegisterBrokerRecord.BrokerFeatureCollection(List.of(new RegisterBrokerRecord.BrokerFeature().setName("metadata.version").setMinSupportedVersion((short)7).setMaxSupportedVersion((short)33)).iterator()))
                .setRack("rack-a").setLogDirs(List.of(directory)));
            append(writer, new FenceBrokerRecord().setId(7).setEpoch(9));
            append(writer, new UnfenceBrokerRecord().setId(7).setEpoch(9));
            append(writer, new BrokerRegistrationChangeRecord().setBrokerId(7).setBrokerEpoch(9).setInControlledShutdown((byte)1));
            append(writer, new RegisterControllerRecord().setControllerId(100).setIncarnationId(new Uuid(9, 10))
                .setEndPoints(new RegisterControllerRecord.ControllerEndpointCollection(List.of(new RegisterControllerRecord.ControllerEndpoint().setName("CONTROLLER").setHost("localhost").setPort(9093).setSecurityProtocol((short)0)).iterator())));
            append(writer, new RegisterControllerRecord().setControllerId(101).setIncarnationId(new Uuid(11, 12)));
            append(writer, new UnregisterControllerRecord().setControllerId(101));
            append(writer, new TopicRecord().setName("oracle-topic").setTopicId(topic));
            append(writer, new PartitionRecord().setTopicId(topic).setPartitionId(0).setReplicas(List.of(7)).setDirectories(List.of(directory)).setIsr(List.of(7)).setLeader(7).setLeaderEpoch(2).setPartitionEpoch(3));
            append(writer, new PartitionChangeRecord().setTopicId(topic).setPartitionId(0).setLeader(-1).setIsr(List.of()).setEligibleLeaderReplicas(List.of(7)).setLastKnownElr(List.of(7)));
            append(writer, new ClearElrRecord().setTopicName("oracle-topic"));
            append(writer, new ConfigRecord().setResourceType((byte)2).setResourceName("oracle-topic").setName("cleanup.policy").setValue("compact"));
            append(writer, new ConfigRecord().setResourceType((byte)2).setResourceName("oracle-topic").setName("removed").setValue("value"));
            append(writer, new ConfigRecord().setResourceType((byte)2).setResourceName("oracle-topic").setName("removed").setValue(null));
            append(writer, new ClientQuotaRecord().setEntity(List.of(new ClientQuotaRecord.EntityData().setEntityType("user").setEntityName("alice"))).setKey("producer_byte_rate").setValue(1000.0));
            append(writer, new AccessControlEntryRecord().setId(acl).setResourceType((byte)2).setResourceName("oracle-topic").setPatternType((byte)3).setPrincipal("User:alice").setHost("*").setOperation((byte)3).setPermissionType((byte)3));
            append(writer, new UserScramCredentialRecord().setName("alice").setMechanism((byte)1).setSalt(new byte[]{1,2}).setStoredKey(new byte[]{3,4}).setServerKey(new byte[]{5,6}).setIterations(4096));
            append(writer, new DelegationTokenRecord().setTokenId("oracle-token").setOwner("User:alice").setRequester("User:bob").setRenewers(List.of("User:carol")).setIssueTimestamp(1000).setMaxTimestamp(3000).setExpirationTimestamp(2000));
            append(writer, new ProducerIdsRecord().setBrokerId(7).setBrokerEpoch(9).setNextProducerId(1000));
            append(writer, new BeginTransactionRecord().setName("aborted"));
            append(writer, new FeatureLevelRecord().setName("aborted.feature").setFeatureLevel((short)1));
            append(writer, new AbortTransactionRecord().setReason("fixture rollback"));
            append(writer, new BeginTransactionRecord().setName("committed"));
            append(writer, new FeatureLevelRecord().setName("committed.feature").setFeatureLevel((short)1));
            append(writer, new EndTransactionRecord());
            append(writer, new FeatureLevelRecord().setName("removed.feature").setFeatureLevel((short)1));
            append(writer, new FeatureLevelRecord().setName("removed.feature").setFeatureLevel((short)0));
            append(writer, new RegisterBrokerRecord().setBrokerId(8).setBrokerEpoch(3).setIncarnationId(new Uuid(11,12)));
            append(writer, new UnregisterBrokerRecord().setBrokerId(8).setBrokerEpoch(3));
            append(writer, new TopicRecord().setName("removed-topic").setTopicId(new Uuid(13,14)));
            append(writer, new RemoveTopicRecord().setTopicId(new Uuid(13,14)));
            append(writer, new AccessControlEntryRecord().setId(new Uuid(15,16)).setResourceType((byte)2).setResourceName("removed").setPatternType((byte)3).setPrincipal("User:bob").setHost("*").setOperation((byte)3).setPermissionType((byte)3));
            append(writer, new RemoveAccessControlEntryRecord().setId(new Uuid(15,16)));
            append(writer, new UserScramCredentialRecord().setName("removed").setMechanism((byte)2).setSalt(new byte[]{1}).setStoredKey(new byte[]{2}).setServerKey(new byte[]{3}).setIterations(4096));
            append(writer, new RemoveUserScramCredentialRecord().setName("removed").setMechanism((byte)2));
            append(writer, new DelegationTokenRecord().setTokenId("removed-token").setOwner("User:alice").setRequester("User:bob").setRenewers(List.of()).setIssueTimestamp(1).setMaxTimestamp(3).setExpirationTimestamp(2));
            append(writer, new RemoveDelegationTokenRecord().setTokenId("removed-token"));
            append(writer, new ClientQuotaRecord().setEntity(List.of(new ClientQuotaRecord.EntityData().setEntityType("user").setEntityName("alice"))).setKey("large").setValue(10000000.0));
            append(writer, new ClientQuotaRecord().setEntity(List.of(new ClientQuotaRecord.EntityData().setEntityType("user").setEntityName("alice"))).setKey("tiny").setValue(0.0001));
            append(writer, new ZkMigrationStateRecord().setZkMigrationState((byte)0));
            append(writer, new NoOpRecord());
        }
    }
}
