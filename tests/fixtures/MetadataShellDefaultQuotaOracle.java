/* Licensed under the Apache License, Version 2.0. */
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.Map;
import org.apache.kafka.common.metadata.ClientQuotaRecord;
import org.apache.kafka.common.metadata.FeatureLevelRecord;
import org.apache.kafka.common.quota.ClientQuotaEntity;
import org.apache.kafka.image.ClientQuotaImage;
import org.apache.kafka.image.ClientQuotasImage;
import org.apache.kafka.image.node.ClientQuotasImageNode;
import org.apache.kafka.metadata.util.BatchFileWriter;
import org.apache.kafka.server.common.ApiMessageAndVersion;

/** Actual official default entity serialization and image-node naming probe. */
public class MetadataShellDefaultQuotaOracle {
    static ClientQuotaEntity entity(String type, String value) {
        var values = new HashMap<String,String>(); values.put(type,value);
        return new ClientQuotaEntity(values);
    }
    public static void main(String[] args) throws Exception {
        var entities = new LinkedHashMap<ClientQuotaEntity,ClientQuotaImage>();
        entities.put(entity("user",null),new ClientQuotaImage(Map.of("producer_byte_rate",100.0)));
        entities.put(entity("user","<default>"),new ClientQuotaImage(Map.of("producer_byte_rate",200.0)));
        entities.put(entity("client-id",null),new ClientQuotaImage(Map.of("producer_byte_rate",300.0)));
        var mixed = new HashMap<String,String>(); mixed.put("client-id","app"); mixed.put("user",null);
        entities.put(new ClientQuotaEntity(mixed),new ClientQuotaImage(Map.of("producer_byte_rate",400.0)));
        entities.put(entity("user","alice"),new ClientQuotaImage(Map.of("producer_byte_rate",1000.0)));
        try (var writer = BatchFileWriter.open(Path.of(args[0]))) {
            writer.append(new ApiMessageAndVersion(new FeatureLevelRecord().setName("metadata.version").setFeatureLevel((short)33),(short)0));
            for (var entry : entities.entrySet()) {
                for (var quota : entry.getValue().quotas().entrySet()) {
                    writer.append(new ApiMessageAndVersion(new ClientQuotaRecord().setEntity(ClientQuotaImage.entityToData(entry.getKey())).setKey(quota.getKey()).setValue(quota.getValue()),(short)0));
                }
            }
        }
        var node = new ClientQuotasImageNode(new ClientQuotasImage(entities));
        var names = new ArrayList<>(node.childNames()); names.sort(String::compareTo);
        for (var name : names) {
            System.out.println("name=" + (name.isEmpty() ? "<empty>" : name) + ";child=" + (node.child(name) == null ? "missing" : "present"));
        }
    }
}
