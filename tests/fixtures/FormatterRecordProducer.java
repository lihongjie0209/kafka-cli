// Test-only exact binary delivery; never used by the native CLI at runtime.
import java.util.Base64;
import java.util.Properties;
import org.apache.kafka.clients.producer.KafkaProducer;
import org.apache.kafka.clients.producer.ProducerRecord;
import org.apache.kafka.common.serialization.ByteArraySerializer;

public class FormatterRecordProducer {
    public static void main(String[] args) throws Exception {
        Properties properties = new Properties();
        properties.put("bootstrap.servers", args[0]);
        properties.put("acks", "all");
        properties.put("delivery.timeout.ms", "15000");
        properties.put("request.timeout.ms", "5000");
        try (KafkaProducer<byte[], byte[]> producer = new KafkaProducer<>(properties,
                new ByteArraySerializer(), new ByteArraySerializer())) {
            byte[] key = args[2].equals("null") ? null : Base64.getDecoder().decode(args[2]);
            byte[] value = Base64.getDecoder().decode(args[3]);
            producer.send(new ProducerRecord<>(args[1], 0, key, value)).get();
        }
    }
}
