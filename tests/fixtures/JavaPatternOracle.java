// Standard-library-only test oracle; never a production runtime dependency.
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.Base64;
import java.util.regex.Pattern;
import java.util.regex.PatternSyntaxException;

public class JavaPatternOracle {
    public static void main(String[] args) throws Exception {
        BufferedReader input = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        String line;
        while ((line = input.readLine()) != null) {
            String[] fields = line.split("\t", -1);
            String expression = new String(Base64.getDecoder().decode(fields[0]), StandardCharsets.UTF_8);
            String text = new String(Base64.getDecoder().decode(fields[1]), StandardCharsets.UTF_8);
            try {
                Pattern pattern = Pattern.compile(expression);
                String[] pieces = pattern.split(text, Integer.parseInt(fields[2]));
                String[] encoded = new String[pieces.length];
                for (int i = 0; i < pieces.length; i++) encoded[i] = Base64.getEncoder().encodeToString(pieces[i].getBytes(StandardCharsets.UTF_8));
                System.out.println(pattern.matcher(text).matches() + "\t" + pieces.length + "\t" + String.join(",", encoded));
            } catch (PatternSyntaxException error) {
                System.out.println("COMPILE_ERROR");
            }
        }
    }
}
