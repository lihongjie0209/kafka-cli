// Public Kafka 4.4 JAR facts; a test oracle, never native runtime code.
// SPDX-License-Identifier: Apache-2.0
import org.apache.kafka.server.common.Feature;
import org.apache.kafka.server.common.MetadataVersion;

public class StorageUnstableCatalog {
    public static void main(String[] args) {
        System.out.println("metadata\t" + MetadataVersion.latestProduction().featureLevel() + "\t"
            + MetadataVersion.latestProduction().version() + "\t" + MetadataVersion.latestTesting().featureLevel()
            + "\t" + MetadataVersion.latestTesting().version());
        for (Feature feature : Feature.PRODUCTION_FEATURES) {
            System.out.println("feature\t" + feature.featureName() + "\t" + feature.latestProduction()
                + "\t" + feature.latestTesting());
        }
    }
}
