/* Licensed under the Apache License, Version 2.0. */
import com.fasterxml.jackson.databind.*;
import com.fasterxml.jackson.databind.node.*;
import java.lang.reflect.*;
import java.nio.*;
import java.nio.file.*;
import java.util.*;
import org.apache.kafka.common.Uuid;
import org.apache.kafka.common.compress.Compression;
import org.apache.kafka.common.protocol.*;
import org.apache.kafka.common.record.internal.*;

/** Official generated serializers and JsonConverters are the field oracle. */
public class DecoderMatrixOracle {
    static final ObjectMapper JSON = new ObjectMapper();
    static final Map<String,String> PACKAGES = Map.of(
        "cluster","org.apache.kafka.common.metadata.",
        "offsets","org.apache.kafka.coordinator.group.generated.",
        "transaction","org.apache.kafka.coordinator.transaction.generated.",
        "share","org.apache.kafka.coordinator.share.generated.",
        "remote","org.apache.kafka.server.log.remote.metadata.storage.generated.",
        "control","org.apache.kafka.common.message.");

    static boolean version(String range,int version) {
        if (range.equals("none")) return false;
        if (range.endsWith("+")) return version >= Integer.parseInt(range.substring(0,range.length()-1));
        if (range.contains("-")) { String[] bounds = range.split("-"); return version >= Integer.parseInt(bounds[0]) && version <= Integer.parseInt(bounds[1]); }
        return version == Integer.parseInt(range);
    }
    static JsonNode struct(JsonNode node,String name) {
        if (node.isObject() && node.has("fields") && (node.path("name").asText().equals(name) || node.path("type").asText().replaceFirst("^\\[\\]","").equals(name))) return node;
        for (JsonNode child:node) { JsonNode found = struct(child,name); if (found != null) return found; }
        return null;
    }
    static Object value(Class<?> type,Type generic,JsonNode field,short version,JsonNode root,int depth) throws Exception {
        if (depth > 16) throw new IllegalArgumentException("schema recursion");
        if (type == String.class) return "oracle-"+field.path("name").asText();
        if (type == byte.class || type == Byte.class) return (byte)7;
        if (type == short.class || type == Short.class) return (short)7;
        if (type == int.class || type == Integer.class) return 7;
        if (type == long.class || type == Long.class) return 1234L;
        if (type == double.class || type == Double.class) return 7.25d;
        if (type == boolean.class || type == Boolean.class) return true;
        if (type == byte[].class) return new byte[]{1,2,3};
        if (type == ByteBuffer.class) return ByteBuffer.wrap(new byte[]{1,2,3});
        if (type == Uuid.class) return new Uuid(1,2);
        if (List.class.isAssignableFrom(type)) {
            Type element = ((ParameterizedType)generic).getActualTypeArguments()[0];
            return List.of(value((Class<?>)element,element,field,version,root,depth+1));
        }
        String kind = field.path("type").asText().replaceFirst("^\\[\\]","");
        JsonNode definition = field.has("fields") ? field : struct(root,kind);
        if (definition == null) throw new IllegalArgumentException("unknown struct "+kind);
        Object object = type.getConstructor().newInstance();
        populate(object,definition,version,root,depth+1);
        return object;
    }
    static void populate(Object object,JsonNode schema,short version,JsonNode root,int depth) throws Exception {
        for (JsonNode field:schema.path("fields")) {
            String range = field.path("versions").asText(field.path("taggedVersions").asText("0+"));
            if (!version(range,version)) continue;
            String setter = "set"+field.path("name").asText();
            Method method = Arrays.stream(object.getClass().getMethods()).filter(m->m.getName().equalsIgnoreCase(setter) && m.getParameterCount()==1).findFirst().orElse(null);
            if (method == null) continue; // Pinned source may contain a newer tagged field.
            Object value = value(method.getParameterTypes()[0],method.getGenericParameterTypes()[0],field,version,root,depth+1);
            if (schema.path("type").asText().equals("data") && field.path("name").asText().equals("Version")) value=version;
            method.invoke(object,value);
        }
    }
    static byte[] body(ApiMessage message,short version) {
        ObjectSerializationCache cache = new ObjectSerializationCache();
        ByteBuffer buffer = ByteBuffer.allocate(message.size(cache,version));
        message.write(new ByteBufferAccessor(buffer),cache,version);
        return buffer.array();
    }
    static void unsigned(ByteBuffer buffer,int value) {
        while (value >= 128) { buffer.put((byte)((value&127)|128)); value >>>=7; } buffer.put((byte)value);
    }
    static byte[] frame(int key,int version,byte[] body) {
        ByteBuffer buffer = ByteBuffer.allocate(body.length+16);
        unsigned(buffer,1); unsigned(buffer,key); unsigned(buffer,version); buffer.put(body);
        return Arrays.copyOf(buffer.array(),buffer.position());
    }
    static byte[] prefixed(int prefix,byte[] body) {
        return ByteBuffer.allocate(body.length+2).putShort((short)prefix).put(body).array();
    }
    static byte[] batch(byte[] key,byte[] value,boolean control) {
        ByteBuffer buffer = MemoryRecords.withRecords(Compression.NONE,new SimpleRecord(1234L,key,value)).buffer();
        byte[] bytes = new byte[buffer.remaining()]; buffer.get(bytes);
        if (control) {
            bytes[22] |= 32;
            java.util.zip.CRC32C crc = new java.util.zip.CRC32C(); crc.update(bytes,21,bytes.length-21);
            ByteBuffer.wrap(bytes).putInt(17,(int)crc.getValue());
        }
        return bytes;
    }
    static JsonNode converted(ApiMessage message,short version) throws Exception {
        Class<?> converter = Class.forName(message.getClass().getName()+"JsonConverter");
        return (JsonNode)converter.getMethod("write",message.getClass(),short.class).invoke(null,message,version);
    }
    public static void main(String[] args) throws Exception {
        JsonNode schemas = JSON.readTree(Path.of(args[0]).toFile());
        ObjectNode corpus = JSON.createObjectNode(); corpus.put("kafka_version","4.3.1");
        corpus.put("generator","DecoderMatrixOracle.java");
        corpus.put("schema_source_commit","89ccd6a1260130e1a5ea83a0aa98a7d397482ace");
        ArrayNode fixtures = corpus.putArray("fixtures"), skipped=corpus.putArray("not_in_oracle"),schemaOnly=corpus.putArray("schema_only_fixtures");
        for (String group:List.of("cluster","offsets","transaction","remote","control","share")) {
            for (JsonNode schema:schemas.path(group)) {
                String name = schema.path("name").asText();
                if (schema.path("type").asText().equals("coordinator-key")) continue;
                Class<?> messageClass;
                try { messageClass = Class.forName(PACKAGES.get(group)+name); }
                catch (ClassNotFoundException e) {
                    skipped.add(group+":"+name);
                    if (name.equals("UnregisterControllerRecord")) {
                        // New in the pinned Apache source after the 4.3.1 jars:
                        // int32 ControllerId, followed by flexible tagged fields.
                        byte[] body=ByteBuffer.allocate(5).putInt(7).put((byte)0).array();
                        ObjectNode fixture=schemaOnly.addObject(); fixture.put("group",group); fixture.put("name",name); fixture.put("version",0);
                        fixture.put("source","apache/kafka 89ccd6a metadata/src/main/resources/common/metadata/UnregisterControllerRecord.json");
                        fixture.putObject("expected").putObject("data").put("controllerId",7);
                        fixture.put("normal",Base64.getEncoder().encodeToString(batch(null,frame(schema.path("apiKey").asInt(),0,body),false)));
                        fixture.put("truncated",Base64.getEncoder().encodeToString(batch(null,frame(schema.path("apiKey").asInt(),0,Arrays.copyOf(body,4)),false)));
                        fixture.put("unknown",Base64.getEncoder().encodeToString(batch(null,frame(schema.path("apiKey").asInt(),32767,body),false)));
                    }
                    continue;
                }
                ApiMessage sample = (ApiMessage)messageClass.getConstructor().newInstance();
                for (short version=sample.lowestSupportedVersion();version<=sample.highestSupportedVersion();version++) {
                    if (!version(schema.path("validVersions").asText(),version)) continue;
                    List<String> variants = new ArrayList<>(List.of("rich"));
                    if (name.equals("ConsumerGroupMemberMetadataValue") || name.equals("StreamsGroupMemberMetadataValue") || name.startsWith("Share")) variants.add("defaults");
                    if (name.equals("ClientQuotaRecord")) variants.addAll(List.of("NaN","Infinity","-Infinity"));
                    for (String variant:variants) {
                    ApiMessage message = (ApiMessage)messageClass.getConstructor().newInstance();
                    if (!variant.equals("defaults")) populate(message,schema,version,schema,0);
                    if (variant.equals("NaN") || variant.contains("Infinity")) {
                        double number = variant.equals("NaN") ? Double.NaN : variant.equals("Infinity") ? Double.POSITIVE_INFINITY : Double.NEGATIVE_INFINITY;
                        messageClass.getMethod("setValue",double.class).invoke(message,number);
                    }
                    int kind = schema.path("apiKey").asInt();
                    byte[] key=null,normal,unknown,truncated;
                    ObjectNode expected = JSON.createObjectNode();
                    if (group.equals("cluster") || group.equals("remote")) {
                        byte[] body=body(message,version);
                        normal=frame(kind,version,body); unknown=frame(kind,32767,body); truncated=frame(kind,version,Arrays.copyOf(body,Math.max(0,body.length-1)));
                        expected.set("data",converted(message,version));
                    } else if (group.equals("control")) {
                        key=ByteBuffer.allocate(4).putShort((short)0).putShort((short)kind).array();
                        normal=body(message,version); unknown=normal.clone(); unknown[0]=0x7f; unknown[1]=(byte)0xff;
                        truncated=Arrays.copyOf(normal,Math.max(0,normal.length-1));
                        expected.set("data",converted(message,version));
                    } else {
                        JsonNode keySchema=null;
                        for (JsonNode candidate:schemas.path(group)) if (candidate.path("apiKey").asInt()==kind && candidate.path("type").asText().equals("coordinator-key")) keySchema=candidate;
                        if (keySchema == null) throw new IllegalArgumentException("missing key for "+name);
                        ApiMessage keyMessage=(ApiMessage)Class.forName(PACKAGES.get(group)+keySchema.path("name").asText()).getConstructor().newInstance();
                        populate(keyMessage,keySchema,(short)0,keySchema,0);
                        key=prefixed(kind,body(keyMessage,(short)0));
                        byte[] body=body(message,version);
                        normal=prefixed(version,body); unknown=prefixed(32767,body); truncated=prefixed(version,Arrays.copyOf(body,Math.max(0,body.length-1)));
                        expected.set("key",converted(keyMessage,(short)0)); expected.set("value",converted(message,version));
                    }
                    ObjectNode fixture=fixtures.addObject(); fixture.put("group",group); fixture.put("name",name+(variant.equals("rich") ? "" : "-"+variant)); fixture.put("version",version); fixture.set("expected",expected);
                    boolean control=group.equals("control");
                    fixture.put("normal",Base64.getEncoder().encodeToString(batch(key,normal,control)));
                    fixture.put("truncated",Base64.getEncoder().encodeToString(batch(key,truncated,control)));
                    fixture.put("unknown",Base64.getEncoder().encodeToString(batch(key,unknown,control)));
                    if (name.startsWith("Share")) {
                        fixture.put("oracle", "Kafka 4.3.1 generated serializer and JsonConverter");
                        fixture.put("tombstone",Base64.getEncoder().encodeToString(batch(key,null,false)));
                        fixture.put("unknown_key",Base64.getEncoder().encodeToString(batch(prefixed(32767,Arrays.copyOfRange(key,2,key.length)),normal,false)));
                        fixture.put("truncated_key",Base64.getEncoder().encodeToString(batch(Arrays.copyOf(key,key.length-1),normal,false)));
                        fixture.put("missing_key",Base64.getEncoder().encodeToString(batch(null,normal,false)));
                        fixture.put("trailing_value",Base64.getEncoder().encodeToString(batch(key,Arrays.copyOf(normal,normal.length+1),false)));
                        fixture.put("huge_key_length",Base64.getEncoder().encodeToString(batch(prefixed(kind,new byte[]{0x7f,(byte)0xff}),normal,false)));
                        if (group.equals("share") && variant.equals("defaults")) {
                            byte[] valueBody=body(message,version);
                            if (valueBody[valueBody.length-2] != 1 || valueBody[valueBody.length-1] != 0)
                                throw new IllegalArgumentException("expected empty StateBatches and tagged fields");
                            byte[] huge=Arrays.copyOf(valueBody,valueBody.length+4);
                            Arrays.fill(huge,valueBody.length-2,valueBody.length+2,(byte)0xff);
                            huge[valueBody.length+2]=0x0f; huge[valueBody.length+3]=0;
                            fixture.put("huge_array",Base64.getEncoder().encodeToString(batch(key,prefixed(version,huge),false)));
                        }
                    }
                    if (group.equals("offsets") && kind==0) {
                        byte[] oldBody=body(message,version),wrong=Arrays.copyOf(oldBody,oldBody.length+8);
                        ByteBuffer.wrap(wrong).putLong(oldBody.length,-1L);
                        fixture.put("invalid_legacy_version",Base64.getEncoder().encodeToString(batch(key,prefixed(1,wrong),false)));
                    }
                    }
                }
            }
        }
        JSON.writerWithDefaultPrettyPrinter().writeValue(Path.of(args[1]).toFile(),corpus);
        System.out.println("official generated record/version cases: "+fixtures.size()+"; schema-only cases: "+schemaOnly.size()+"; unavailable classes: "+skipped);
    }
}
