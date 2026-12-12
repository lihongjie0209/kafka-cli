// Public JDK Pattern/Matcher and String APIs only; a test oracle, never runtime.
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.Base64;
import java.util.StringJoiner;
import java.util.regex.Pattern;
import java.util.regex.PatternSyntaxException;

public class JavaUtf16PatternOracle {
    static String units(String value) {
        StringBuilder result = new StringBuilder();
        for (int i = 0; i < value.length(); i++) result.append(String.format("%04X", (int)value.charAt(i)));
        return result.toString();
    }
    static String text(String hex) {
        if (hex.length() % 4 != 0) throw new IllegalArgumentException("invalid UTF16 units");
        char[] units = new char[hex.length() / 4];
        for (int i = 0; i < units.length; i++) units[i] = (char)Integer.parseInt(hex.substring(4*i,4*i+4),16);
        return new String(units);
    }
    static String bytes(String value) {
        return Base64.getEncoder().encodeToString(value.getBytes(StandardCharsets.UTF_8));
    }
    public static void main(String[] args) throws Exception {
        BufferedReader input = new BufferedReader(new InputStreamReader(System.in,StandardCharsets.UTF_8));
        String line;
        while ((line = input.readLine()) != null) {
            String[] fields = line.split("\t",-1);
            String expression = new String(Base64.getDecoder().decode(fields[0]),StandardCharsets.UTF_8);
            String value = text(fields[1]);
            try {
                Pattern pattern = Pattern.compile(expression);
                String[] parts = pattern.split(value,Integer.parseInt(fields[2]));
                StringJoiner split = new StringJoiner(",");
                for (String part : parts) split.add(units(part));
                StringJoiner matches = new StringJoiner("|");
                var matcher = pattern.matcher(value);
                while (matcher.find()) {
                    StringBuilder match = new StringBuilder();
                    match.append(matcher.start()).append(':').append(matcher.end()).append(':').append(bytes(matcher.group()));
                    for (int group = 1; group <= matcher.groupCount(); group++) {
                        match.append('/');
                        if (matcher.start(group) < 0) match.append('n');
                        else match.append(matcher.start(group)).append(':').append(matcher.end(group)).append(':').append(bytes(matcher.group(group)));
                    }
                    matches.add(match);
                }
                System.out.println(pattern.matcher(value).matches() + "\t" + parts.length + "\t" + split + "\t" + matches);
            } catch (PatternSyntaxException error) {
                System.out.println("COMPILE_ERROR");
            }
        }
    }
}
