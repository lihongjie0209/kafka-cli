// Public CharsetDecoder API fact generator; no JDK implementation is copied.
// SPDX-License-Identifier: Apache-2.0
import java.io.*;
import java.nio.*;
import java.nio.charset.*;
import java.nio.file.*;
import java.util.*;
import java.util.zip.GZIPOutputStream;

public class GenerateJdkMultibyte {
    static final int ERROR = 0x80000000, NODE = 0x40000000, POOL = 0x20000000, GB = 0x10000000;
    final CharsetDecoder decoder;
    final CharBuffer output = CharBuffer.allocate(16);
    final ArrayList<int[]> nodes = new ArrayList<>();
    final HashMap<IntBuffer,Integer> intern = new HashMap<>();
    final ArrayList<String> pool = new ArrayList<>();
    final ArrayList<int[]> ranges = new ArrayList<>();
    final boolean gb;
    GenerateJdkMultibyte(Charset charset) { decoder=charset.newDecoder(); gb=charset.name().equals("GB18030"); }
    int probe(byte[] prefix) {
        decoder.reset(); output.clear(); var input=ByteBuffer.wrap(prefix);
        CoderResult result=decoder.decode(input,output,false);
        if (result.isError()) {
            if (input.position()!=0 || output.position()!=0) throw new IllegalStateException("partial token error");
            return ERROR|result.length();
        }
        if (output.position()!=0) {
            if (input.hasRemaining()) throw new IllegalStateException("partial output token");
            output.flip(); String text=output.toString();
            if (text.codePointCount(0,text.length())==1) return text.codePointAt(0);
            int index=pool.indexOf(text);
            if (index<0) { index=pool.size();pool.add(text); }
            return POOL|index;
        }
        if (input.position()!=0 || !result.isUnderflow()) throw new IllegalStateException("stateful token");
        return -1;
    }
    int node(byte[] prefix) {
        if (prefix.length>=4) throw new IllegalStateException("token wider than four bytes");
        int[] entries=new int[256];
        for (int value=0;value<256;value++) {
            byte[] token=Arrays.copyOf(prefix,prefix.length+1);token[prefix.length]=(byte)value;
            int item=probe(token);
            if (item==-1) {
                if (gb && token.length==2) item=GB;
                else item=NODE|node(token);
            }
            entries[value]=item;
        }
        IntBuffer key=IntBuffer.wrap(entries).asReadOnlyBuffer();
        Integer existing=intern.get(key);if(existing!=null)return existing;
        int index=nodes.size();nodes.add(entries);intern.put(key,index);return index;
    }
    void gbRanges() {
        int start=0, previous=-2, base=-2;
        for (int index=0;index<126*10*126*10;index++) {
            int rest=index;
            byte fourth=(byte)(rest%10+0x30);rest/=10;
            byte third=(byte)(rest%126+0x81);rest/=126;
            byte second=(byte)(rest%10+0x30);rest/=10;
            int value=probe(new byte[]{(byte)(rest+0x81),second,third,fourth});
            if (value<0) value=-1;
            if (index==0) { base=value; }
            else if (!((previous==-1 && value==-1) || (previous>=0 && value==previous+1))) {
                ranges.add(new int[]{start,index-1,base});start=index;base=value;
            }
            previous=value;
        }
        ranges.add(new int[]{start,126*10*126*10-1,base});
    }
    String generate() throws IOException {
        int root=node(new byte[0]); if (gb) gbRanges();
        var bytes=new ByteArrayOutputStream();
        try (var output=new DataOutputStream(new GZIPOutputStream(bytes))) {
            output.writeInt(0x4a435332);output.writeInt(root);output.writeInt(nodes.size());output.writeInt(pool.size());output.writeInt(ranges.size());
            for (int[] node:nodes) for(int entry:node)output.writeInt(entry);
            for (String text:pool) { output.writeInt(text.length());for(char unit:text.toCharArray())output.writeChar(unit); }
            for (int[] range:ranges)for(int value:range)output.writeInt(value);
        }
        return Base64.getEncoder().encodeToString(bytes.toByteArray());
    }
    public static void main(String[] args) throws Exception {
        Path output=Path.of(args[0]);Files.createDirectories(output);
        String[] names={"Big5","Big5-HKSCS","EUC-JP","EUC-KR","GB18030","GB2312","GBK","JIS_X0212-1990","Shift_JIS","windows-31j","x-Big5-HKSCS-2001","x-Big5-Solaris","x-euc-jp-linux","x-EUC-TW","x-eucJP-Open","x-IBM1381","x-IBM1383","x-IBM29626C","x-IBM300","x-IBM33722","x-IBM834","x-IBM942","x-IBM942C","x-IBM943","x-IBM943C","x-IBM948","x-IBM949","x-IBM949C","x-IBM950","x-IBM964","x-IBM970","x-JIS0208","x-Johab","x-MS932_0213","x-MS950-HKSCS","x-MS950-HKSCS-XP","x-mswin-936","x-PCK","x-SJIS_0213","x-windows-949","x-windows-950"};
        for (String name:names) {
            var generator=new GenerateJdkMultibyte(Charset.forName(name));
            String encoded=generator.generate();Files.writeString(output.resolve(name+".b64"),encoded+"\n");
            System.out.println(name+" nodes="+generator.nodes.size()+" pool="+generator.pool.size()+" ranges="+generator.ranges.size()+" gzip-base64="+encoded.length());
        }
    }
}
