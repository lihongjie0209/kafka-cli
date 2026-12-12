// Public CharsetDecoder control-state/token facts; no JDK implementation copied.
// SPDX-License-Identifier: Apache-2.0
import java.io.*;
import java.nio.*;
import java.nio.charset.*;
import java.nio.file.*;
import java.security.*;
import java.util.*;
import java.util.zip.GZIPOutputStream;

public class GenerateJdkStateful extends GenerateJdkMultibyte {
    final Charset charset;
    final ArrayList<byte[]> prefixes=new ArrayList<>();
    final HashMap<String,Integer> fingerprints=new HashMap<>();
    final HashMap<String,Integer> histories=new HashMap<>();
    final ArrayList<byte[]> witnesses=new ArrayList<>();
    final HashMap<String,Integer> signatures=new HashMap<>();
    final ArrayList<int[]> effects=new ArrayList<>();
    final HashMap<Long,Integer> effectIndices=new HashMap<>();
    final CharsetDecoder observer;
    boolean observeEffects=false;
    int currentState;
    byte[] prefix;
    GenerateJdkStateful(Charset charset) throws Exception {
        super(charset);this.charset=charset;
        observer=charset.newDecoder();
        prefixes.add(new byte[0]);fingerprints.put(fingerprint(new byte[0]),0);histories.put("",0);
    }
    byte[][] prologues() {
        String name=charset.name();
        if(name.contains("CN"))return new byte[][]{{},{14},{27,'N'},{27,'O'}};
        if(name.contains("JP") || name.contains("jp") || name.contains("5022"))return new byte[][]{{},{15}};
        return new byte[][]{{}};
    }
    String fingerprint(byte[] history) throws Exception {
        MessageDigest digest=MessageDigest.getInstance("SHA-256");
        var decoder=charset.newDecoder().onMalformedInput(CodingErrorAction.REPLACE).onUnmappableCharacter(CodingErrorAction.REPLACE);
        var prefix=ByteBuffer.wrap(history);var output=CharBuffer.allocate(32);
        for(byte[] prologue:prologues()) {
            byte[] witness=Arrays.copyOf(prologue,prologue.length+2);var input=ByteBuffer.wrap(witness);
            for(int first=0;first<256;first++) {
                witness[prologue.length]=(byte)first;
                for(int second=0;second<256;second++) {
                    witness[prologue.length+1]=(byte)second;
                    decoder.reset();prefix.rewind();output.clear();
                    if(!decoder.decode(prefix,output,false).isUnderflow() || prefix.hasRemaining() || output.position()!=0)
                        throw new IllegalStateException("invalid control-state history");
                    input.rewind();
                    if(!decoder.decode(input,output,true).isUnderflow() || !decoder.flush(output).isUnderflow())
                        throw new IllegalStateException("control-state witness overflow");
                    digest.update((byte)(output.position()>>8));digest.update((byte)output.position());
                    output.flip();while(output.hasRemaining()){char unit=output.get();digest.update((byte)(unit>>8));digest.update((byte)unit);}
                }
            }
        }
        return HexFormat.of().formatHex(digest.digest());
    }
    int state(byte[] history) {
        try {
            String raw=HexFormat.of().formatHex(history);Integer known=histories.get(raw);if(known!=null)return known;
            String key=fingerprint(history);Integer index=fingerprints.get(key);
            if(index==null) {
                if(prefixes.size()>=512 || history.length>64)throw new IllegalStateException("control-state observation bound");
                index=prefixes.size();prefixes.add(history);fingerprints.put(key,index);
            }
            histories.put(raw,index);return index;
        } catch(Exception failure) { throw new IllegalStateException(failure); }
    }
    String outcome(byte[] history,byte[] token,byte[] witness) {
        byte[] input=token==null?history:Arrays.copyOf(history,history.length+token.length);
        if(token!=null)System.arraycopy(token,0,input,history.length,token.length);
        observer.reset().onMalformedInput(CodingErrorAction.REPORT).onUnmappableCharacter(CodingErrorAction.REPORT);
        var buffer=CharBuffer.allocate(32);
        CoderResult initial=observer.decode(ByteBuffer.wrap(input),buffer,false);
        if(initial.isOverflow())throw new IllegalStateException("state observer overflow");
        buffer.clear();observer.onMalformedInput(CodingErrorAction.REPLACE).onUnmappableCharacter(CodingErrorAction.REPLACE);
        if(!observer.decode(ByteBuffer.wrap(witness),buffer,true).isUnderflow() || !observer.flush(buffer).isUnderflow())
            throw new IllegalStateException("post-token state witness overflow");
        buffer.flip();return buffer.toString();
    }
    String signature(byte[] history,byte[] token) {
        var result=new StringBuilder();
        for(byte[] witness:witnesses){String text=outcome(history,token,witness);result.append(text.length()).append(':').append(text);}
        return result.toString();
    }
    byte[] distinguish(byte[] left,byte[] right) {
        for(byte[] prologue:prologues()) {
            byte[] witness=Arrays.copyOf(prologue,prologue.length+2);
            for(int first=0;first<256;first++)for(int second=0;second<256;second++) {
                witness[prologue.length]=(byte)first;witness[prologue.length+1]=(byte)second;
                if(!outcome(left,null,witness).equals(outcome(right,null,witness)))return witness;
            }
        }
        throw new IllegalStateException("indistinguishable full-signature states");
    }
    void selectWitnesses() {
        while(true) {
            var known=new HashMap<String,Integer>();boolean complete=true;
            for(int index=0;index<prefixes.size();index++) {
                Integer previous=known.putIfAbsent(signature(prefixes.get(index),null),index);
                if(previous!=null) {
                    witnesses.add(distinguish(prefixes.get(previous),prefixes.get(index)));complete=false;break;
                }
            }
            if(complete){signatures.putAll(known);return;}
        }
    }
    int effect(int entry,byte[] token) {
        if(!observeEffects)return entry;
        Integer next=signatures.get(signature(prefix,token));
        if(next==null)throw new IllegalStateException("unknown post-token state "+charset.name()+"/"+HexFormat.of().formatHex(token));
        if(next==currentState)return entry;
        long key=((long)next<<32)|Integer.toUnsignedLong(entry);Integer index=effectIndices.get(key);
        if(index==null){index=effects.size();effects.add(new int[]{next,entry});effectIndices.put(key,index);}
        return 0x60000000|index;
    }
    @Override int probe(byte[] token) {
        byte[] combined=Arrays.copyOf(prefix,prefix.length+token.length);
        System.arraycopy(token,0,combined,prefix.length,token.length);
        decoder.reset();output.clear();var input=ByteBuffer.wrap(combined);
        CoderResult result=decoder.decode(input,output,false);
        if(result.isError()) {
            if(input.position()!=prefix.length || output.position()!=0)throw new IllegalStateException("partial stateful token error");
            return effect(ERROR|result.length(),token);
        }
        if(output.position()!=0) {
            if(input.hasRemaining())throw new IllegalStateException("partial stateful output token");
            output.flip();String text=output.toString();
            if(text.codePointCount(0,text.length())==1)return effect(text.codePointAt(0),token);
            int index=pool.indexOf(text);if(index<0){index=pool.size();pool.add(text);}return effect(POOL|index,token);
        }
        if(input.position()==prefix.length && result.isUnderflow())return -1;
        if(input.position()==combined.length)return 0x30000000|state(combined);
        throw new IllegalStateException("partial stateful control token");
    }
    @Override String generate() throws IOException {
        var roots=new ArrayList<Integer>();
        for(int index=0;index<prefixes.size();index++) {
            currentState=index;prefix=prefixes.get(index);roots.add(node(new byte[0]));
            System.out.println(charset.name()+" state="+index+" discovered="+prefixes.size());System.out.flush();
        }
        selectWitnesses();observeEffects=true;nodes.clear();intern.clear();pool.clear();roots.clear();
        for(int index=0;index<prefixes.size();index++) {
            currentState=index;prefix=prefixes.get(index);roots.add(node(new byte[0]));
        }
        var bytes=new ByteArrayOutputStream();
        try(var output=new DataOutputStream(new GZIPOutputStream(bytes))) {
            output.writeInt(0x4a435334);output.writeInt(roots.size());output.writeInt(nodes.size());output.writeInt(pool.size());output.writeInt(effects.size());
            for(int root:roots)output.writeInt(root);
            for(int[] node:nodes)for(int entry:node)output.writeInt(entry);
            for(String text:pool){output.writeInt(text.length());for(char unit:text.toCharArray())output.writeChar(unit);}
            for(int[] effect:effects){output.writeInt(effect[0]);output.writeInt(effect[1]);}
        }
        return Base64.getEncoder().encodeToString(bytes.toByteArray());
    }
    public static void main(String[] args) throws Exception {
        Path output=Path.of(args[0]);Files.createDirectories(output);
        String[] names={"x-IBM930","x-IBM933","x-IBM935","x-IBM937","x-IBM939","x-IBM1364","ISO-2022-JP","ISO-2022-JP-2","ISO-2022-CN","ISO-2022-KR","x-ISO-2022-CN-CNS","x-ISO-2022-CN-GB","x-windows-50220","x-windows-50221","x-windows-iso2022jp"};
        for(String name:names) {
            var generator=new GenerateJdkStateful(Charset.forName(name));String encoded=generator.generate();
            Files.writeString(output.resolve(name+".b64"),encoded+"\n");
            System.out.println("COMPLETE "+name+" states="+generator.prefixes.size()+" nodes="+generator.nodes.size()+" gzip-base64="+encoded.length());
        }
    }
}
