/* Test-only broker plugin. The Rust CLI never loads this Java class. */
import org.apache.kafka.server.log.remote.storage.*;
import java.io.*;
import java.nio.ByteBuffer;
import java.nio.file.*;
import java.util.*;

/** Local filesystem remote store for a real Kafka offload/read-back fixture. */
public final class FixtureRemoteStorage implements RemoteStorageManager {
    private Path root;
    public void configure(Map<String, ?> properties) {
        root = Path.of(properties.get("dir").toString());
        try { Files.createDirectories(root); }
        catch (IOException error) { throw new UncheckedIOException(error); }
    }
    private Path directory(RemoteLogSegmentMetadata metadata) {
        return root.resolve(metadata.remoteLogSegmentId().id().toString());
    }
    private void copy(Path source, Path target) throws IOException {
        Files.copy(source, target, StandardCopyOption.REPLACE_EXISTING);
    }
    public Optional<RemoteLogSegmentMetadata.CustomMetadata> copyLogSegmentData(
            RemoteLogSegmentMetadata metadata, LogSegmentData data) throws RemoteStorageException {
        try {
            Path target = directory(metadata); Files.createDirectories(target);
            copy(data.logSegment(), target.resolve("segment"));
            copy(data.offsetIndex(), target.resolve("OFFSET"));
            copy(data.timeIndex(), target.resolve("TIMESTAMP"));
            copy(data.producerSnapshotIndex(), target.resolve("PRODUCER_SNAPSHOT"));
            if (data.transactionIndex().isPresent()) copy(data.transactionIndex().get(), target.resolve("TRANSACTION"));
            ByteBuffer epochs = data.leaderEpochIndex().duplicate();
            byte[] bytes = new byte[epochs.remaining()]; epochs.get(bytes);
            Files.write(target.resolve("LEADER_EPOCH"), bytes);
            Files.writeString(target.resolve("offsets"), metadata.startOffset() + ":" + metadata.endOffset());
            return Optional.empty();
        } catch (IOException error) { throw new RemoteStorageException(error); }
    }
    public InputStream fetchLogSegment(RemoteLogSegmentMetadata metadata, int start) throws RemoteStorageException {
        return fetchLogSegment(metadata, start, Integer.MAX_VALUE);
    }
    public InputStream fetchLogSegment(RemoteLogSegmentMetadata metadata, int start, int end) throws RemoteStorageException {
        try {
            byte[] data = Files.readAllBytes(directory(metadata).resolve("segment"));
            return new ByteArrayInputStream(Arrays.copyOfRange(data, start, Math.min(data.length, end + (end == Integer.MAX_VALUE ? 0 : 1))));
        } catch (IOException error) { throw new RemoteResourceNotFoundException(error); }
    }
    public InputStream fetchIndex(RemoteLogSegmentMetadata metadata, IndexType index) throws RemoteStorageException {
        try { return Files.newInputStream(directory(metadata).resolve(index.name())); }
        catch (IOException error) { throw new RemoteResourceNotFoundException(error); }
    }
    public void deleteLogSegmentData(RemoteLogSegmentMetadata metadata) throws RemoteStorageException {
        Path directory = directory(metadata);
        if (!Files.exists(directory)) return;
        try (var files = Files.list(directory)) {
            for (Path file : files.toList()) Files.delete(file);
            Files.delete(directory);
        } catch (IOException error) { throw new RemoteStorageException(error); }
    }
    public void close() { }
}
