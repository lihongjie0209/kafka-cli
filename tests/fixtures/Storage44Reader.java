/* Licensed under the Apache License, Version 2.0. */
import java.util.TreeMap;
import org.apache.kafka.common.metadata.FeatureLevelRecord;
import java.nio.file.Path;
import java.nio.file.Files;
import org.apache.kafka.metadata.util.BatchFileReader;

/** Read the actual binary bootstrap checkpoint through Kafka's own reader. */
public class Storage44Reader {
    public static void main(String[] args) throws Exception {
        var features = new TreeMap<String, Short>();
        Path file = Path.of(args[0]).resolve("bootstrap.checkpoint");
        if (!Files.isRegularFile(file))
            file = Path.of(args[0]).resolve("__cluster_metadata-0/00000000000000000000-0000000000.checkpoint");
        if (!Files.isRegularFile(file))
            throw new IllegalArgumentException("no actual bootstrap checkpoint/snapshot in " + args[0]);
        System.err.println("reader-file=" + file);
        try (var reader = new BatchFileReader.Builder().setPath(file.toString()).build()) {
            while (reader.hasNext()) {
                var batch = reader.next();
                if (batch.isControl()) continue;
                for (var record : batch.batch().records()) {
                    if (!(record.message() instanceof FeatureLevelRecord feature))
                        throw new IllegalArgumentException("unexpected bootstrap record " + record.message());
                    if (features.put(feature.name(), feature.featureLevel()) != null)
                        throw new IllegalArgumentException("duplicate feature " + feature.name());
                }
            }
        }
        if (!features.containsKey("metadata.version")) throw new IllegalArgumentException("missing metadata version");
        for (var entry : features.entrySet())
            System.out.println(entry.getKey() + "=" + entry.getValue());
    }
}
