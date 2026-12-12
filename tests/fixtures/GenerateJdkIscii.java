// Public CharsetDecoder observation generator; no JDK implementation is copied.
// SPDX-License-Identifier: Apache-2.0
import java.io.*;
import java.nio.*;
import java.nio.charset.*;
import java.nio.file.*;
import java.util.*;
import java.util.zip.GZIPOutputStream;

public class GenerateJdkIscii {
    static final Charset CHARSET = Charset.forName("x-ISCII91");
    record Observation(String signature,String finish,String[] outputs) {}
    static String decoded(byte[] prefix, boolean finish) {
        var decoder=CHARSET.newDecoder().onMalformedInput(CodingErrorAction.REPLACE)
            .onUnmappableCharacter(CodingErrorAction.REPLACE);
        var input=ByteBuffer.wrap(prefix);var output=CharBuffer.allocate(prefix.length*2+8);
        CoderResult result=decoder.decode(input,output,finish);
        if (!result.isUnderflow() || input.hasRemaining()) throw new IllegalStateException("non-consumed ISCII prefix");
        if (finish && !decoder.flush(output).isUnderflow()) throw new IllegalStateException("ISCII flush overflow");
        output.flip();return output.toString();
    }
    static void units(StringBuilder key,String value) {
        for (char unit:value.toCharArray()) {
            key.append(Integer.toHexString(0x10000|unit),1,5);
        }
        key.append(';');
    }
    static Observation observe(byte[] prefix) {
        String before=decoded(prefix,false);
        String finish=decoded(prefix,true).substring(before.length());
        var key=new StringBuilder();units(key,finish);
        String[] outputs=new String[256];
        for (int value=0;value<256;value++) {
            byte[] next=Arrays.copyOf(prefix,prefix.length+1);next[prefix.length]=(byte)value;
            String emitted=decoded(next,false);
            if (!emitted.startsWith(before)) throw new IllegalStateException("non-prefix ISCII output");
            outputs[value]=emitted.substring(before.length());units(key,outputs[value]);
            units(key,decoded(next,true).substring(emitted.length()));
        }
        return new Observation(key.toString(),finish,outputs);
    }
    static int intern(ArrayList<String> pool,String value) {
        int index=pool.indexOf(value);if(index>=0)return index;
        pool.add(value);return pool.size()-1;
    }
    public static void main(String[] args) throws Exception {
        var prefixes=new ArrayList<byte[]>();var observations=new ArrayList<Observation>();
        var indices=new HashMap<String,Integer>();var transitions=new ArrayList<int[]>();
        prefixes.add(new byte[0]);Observation initial=observe(new byte[0]);observations.add(initial);indices.put(initial.signature(),0);
        for (int state=0;state<prefixes.size();state++) {
            if (prefixes.size()>512)throw new IllegalStateException("ISCII observation state bound");
            byte[] prefix=prefixes.get(state);if(prefix.length>64)throw new IllegalStateException("ISCII prefix bound");
            int[] row=new int[256];transitions.add(row);
            for (int value=0;value<256;value++) {
                byte[] next=Arrays.copyOf(prefix,prefix.length+1);next[prefix.length]=(byte)value;
                Observation observation=observe(next);Integer index=indices.get(observation.signature());
                if (index==null) {
                    index=prefixes.size();prefixes.add(next);observations.add(observation);indices.put(observation.signature(),index);
                }
                row[value]=index;
            }
        }
        var pool=new ArrayList<String>();
        for (Observation observation:observations) {
            intern(pool,observation.finish());for(String text:observation.outputs())intern(pool,text);
        }
        var bytes=new ByteArrayOutputStream();
        try (var output=new DataOutputStream(new GZIPOutputStream(bytes))) {
            output.writeInt(0x4a434653);output.writeInt(observations.size());output.writeInt(pool.size());
            for(String text:pool) { output.writeInt(text.length());for(char unit:text.toCharArray())output.writeChar(unit); }
            for(int state=0;state<observations.size();state++) {
                Observation observation=observations.get(state);output.writeInt(intern(pool,observation.finish()));
                for(int value=0;value<256;value++) {
                    output.writeInt(transitions.get(state)[value]);output.writeInt(intern(pool,observation.outputs()[value]));
                }
            }
        }
        Files.writeString(Path.of(args[0]),Base64.getEncoder().encodeToString(bytes.toByteArray())+"\n");
        System.out.println("public ISCII observations states="+observations.size()+" pool="+pool.size()+" compressed="+bytes.size());
    }
}
