/* Licensed under the Apache License, Version 2.0. */
import java.io.PrintWriter;
import java.util.Arrays;
import java.util.Optional;
import org.apache.kafka.shell.command.Commands;
import org.apache.kafka.shell.state.MetadataShellState;

/** Exercise official shell-only handlers without JLine/terminal decoration. */
public class MetadataShellCommandsOracle {
    public static void main(String[] args) throws Exception {
        var state = new MetadataShellState();
        var writer = new PrintWriter(System.out, true);
        var commands = new Commands(true);
        for (String argument : args) {
            commands.parseCommand(Arrays.asList(argument.split(" "))).run(Optional.empty(), writer, state);
            writer.flush();
        }
    }
}
