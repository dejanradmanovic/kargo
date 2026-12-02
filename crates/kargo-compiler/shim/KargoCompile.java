// Kargo's Kotlin Build Tools API shim.
//
// The Build Tools API is a JVM interface, so reaching it needs JVM code. This
// file is the whole of it: Kargo compiles it with the JDK it already manages
// (see shim.rs) and runs it as `java -cp <impl jars>:<shim> KargoCompile <spec>`.
//
// Two rules keep it honest, and both exist so the Rust side needs no second
// implementation of anything:
//
//   1. Diagnostics are printed in kotlinc's own text format, so
//      `kotlinc::parse_diagnostics` reads this backend's output with no
//      special case. The severity is only knowable here -- the API reports it
//      by which logger method it calls -- so the translation belongs here.
//   2. Exit codes separate "the code does not compile" (1) from "the backend
//      could not run" (2), which is what lets Kargo fall back to spawning
//      kotlinc rather than reporting a build failure it cannot explain.

import java.io.IOException;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

import org.jetbrains.kotlin.buildtools.api.CompilationResult;
import org.jetbrains.kotlin.buildtools.api.ExecutionPolicy;
import org.jetbrains.kotlin.buildtools.api.KotlinLogger;
import org.jetbrains.kotlin.buildtools.api.KotlinToolchains;
import org.jetbrains.kotlin.buildtools.api.SourcesChanges;
import org.jetbrains.kotlin.buildtools.api.jvm.JvmPlatformToolchain;
import org.jetbrains.kotlin.buildtools.api.jvm.JvmSnapshotBasedIncrementalCompilationConfiguration;
import org.jetbrains.kotlin.buildtools.api.jvm.operations.JvmCompilationOperation;

public final class KargoCompile {

    /** The code does not compile. A normal outcome, reported as diagnostics. */
    private static final int EXIT_COMPILATION_ERROR = 1;

    /** The backend itself failed, so the caller should fall back to kotlinc. */
    private static final int EXIT_BACKEND_ERROR = 2;

    public static void main(String[] argv) {
        if (argv.length != 1) {
            System.err.println("usage: KargoCompile <spec-file>");
            System.exit(EXIT_BACKEND_ERROR);
        }

        try {
            System.exit(compile(readSpec(Paths.get(argv[0]))));
        } catch (Throwable failure) {
            // Anything reaching here is the backend, not the user's code: a
            // missing jar, an API that moved, an unreadable spec. Printing the
            // trace is what makes that diagnosable from Kargo's `-v` output.
            System.err.println("kargo-bta: " + failure);
            failure.printStackTrace();
            System.exit(EXIT_BACKEND_ERROR);
        }
    }

    private static int compile(Map<String, List<String>> spec) throws Exception {
        KotlinToolchains toolchains = KotlinToolchains.loadImplementation(paths(spec.get("impl")));
        JvmPlatformToolchain jvm = JvmPlatformToolchain.from(toolchains);

        JvmCompilationOperation.Builder builder =
                jvm.jvmCompilationOperationBuilder(paths(spec.get("source")), one(spec, "out"));
        builder.getCompilerArguments().applyArgumentStrings(strings(spec.get("arg")));
        builder.set(JvmCompilationOperation.INCREMENTAL_COMPILATION, incrementalConfiguration(spec, builder));

        DiagnosticLogger logger = new DiagnosticLogger();
        CompilationResult result;
        try (KotlinToolchains.BuildSession session = toolchains.createBuildSession()) {
            result = session.executeOperation(builder.build(), executionPolicy(spec, toolchains), logger);
        }

        return result == CompilationResult.COMPILATION_SUCCESS ? 0 : EXIT_COMPILATION_ERROR;
    }

    /// Where the compiler runs: a reused daemon, or this JVM.
    ///
    /// The daemon is a separate long-lived JVM, so the compiler it holds stays
    /// JIT-warm between builds -- which is most of what a second build costs
    /// when the work itself is one file. In-process is the fallback, and what
    /// a one-shot build wants: there is nothing to reuse a daemon for, and
    /// starting one leaves a JVM behind.
    ///
    /// Kargo owns the run directory rather than taking the default, so the
    /// daemon it starts is the daemon it can find again: a run directory per
    /// compiler version is also the invalidation rule, since a daemon holds
    /// one compiler and cannot serve another.
    private static ExecutionPolicy executionPolicy(Map<String, List<String>> spec, KotlinToolchains toolchains) {
        List<String> runDir = spec.get("daemon-run-dir");
        if (runDir == null || runDir.isEmpty()) {
            return toolchains.createInProcessExecutionPolicy();
        }

        ExecutionPolicy.WithDaemon.Builder daemon = toolchains.daemonExecutionPolicyBuilder();
        daemon.set(ExecutionPolicy.WithDaemon.DAEMON_RUN_DIR_PATH, Paths.get(runDir.get(0)));
        daemon.set(ExecutionPolicy.WithDaemon.LOGS_PATH, Paths.get(runDir.get(0)).resolve("logs"));
        // Bounded, because nothing prunes them and a daemon outlives many
        // builds.
        daemon.set(ExecutionPolicy.WithDaemon.LOGS_FILE_SIZE_LIMIT, 1024L * 1024L);
        daemon.set(ExecutionPolicy.WithDaemon.LOGS_FILE_COUNT_LIMIT, 3);

        List<String> idle = spec.get("daemon-idle-millis");
        if (idle != null && !idle.isEmpty()) {
            daemon.set(ExecutionPolicy.WithDaemon.SHUTDOWN_DELAY_MILLIS, Long.parseLong(idle.get(0)));
        }

        List<String> jvmArgs = spec.get("daemon-jvm-arg");
        if (jvmArgs != null && !jvmArgs.isEmpty()) {
            daemon.set(ExecutionPolicy.WithDaemon.JVM_ARGUMENTS, jvmArgs);
        }
        return daemon.build();
    }

    /// Incremental compilation against the state in `work`.
    ///
    /// `ToBeCalculated` hands the change detection to the implementation,
    /// which tracks it in `work` -- so Kargo passes the whole source list every
    /// build and the backend decides what of it to recompile. The alternative
    /// would be Kargo computing a changed set, which is the dependency
    /// tracking this whole shim exists to avoid reimplementing.
    private static JvmSnapshotBasedIncrementalCompilationConfiguration incrementalConfiguration(
            Map<String, List<String>> spec, JvmCompilationOperation.Builder builder) {
        Path work = one(spec, "work");
        JvmSnapshotBasedIncrementalCompilationConfiguration.Builder incremental =
                builder.snapshotBasedIcConfigurationBuilder(
                        work,
                        SourcesChanges.ToBeCalculated.INSTANCE,
                        paths(spec.get("snapshot")),
                        work.resolve("shrunk-classpath-snapshot.bin"));

        incremental.set(JvmSnapshotBasedIncrementalCompilationConfiguration.ROOT_PROJECT_DIR, one(spec, "root"));
        incremental.set(
                JvmSnapshotBasedIncrementalCompilationConfiguration.MODULE_BUILD_DIR, one(spec, "module-build"));
        return incremental.build();
    }

    /// Read the spec: one `key=value` per line, keys repeating to make a list.
    ///
    /// A file rather than arguments because the source list alone exceeds the
    /// Windows command-line limit on a project of any size, the same reason
    /// `argfile.rs` exists for kotlinc.
    private static Map<String, List<String>> readSpec(Path file) throws IOException {
        Map<String, List<String>> spec = new LinkedHashMap<>();
        for (String line : Files.readAllLines(file, StandardCharsets.UTF_8)) {
            int separator = line.indexOf('=');
            if (line.isBlank() || separator < 0) {
                continue;
            }
            spec.computeIfAbsent(line.substring(0, separator), key -> new ArrayList<>())
                    .add(line.substring(separator + 1));
        }
        return spec;
    }

    private static List<String> strings(List<String> values) {
        return values == null ? List.of() : values;
    }

    private static List<Path> paths(List<String> values) {
        List<Path> paths = new ArrayList<>();
        for (String value : strings(values)) {
            paths.add(Paths.get(value));
        }
        return paths;
    }

    private static Path one(Map<String, List<String>> spec, String key) {
        List<String> values = spec.get(key);
        if (values == null || values.isEmpty()) {
            throw new IllegalArgumentException("the spec is missing `" + key + "`");
        }
        return Paths.get(values.get(0));
    }

    /// Translates the API's reports into the lines kotlinc would have written.
    private static final class DiagnosticLogger implements KotlinLogger {

        /// `file:///path/File.kt:12:5 message`, which is how the API reports a
        /// diagnostic that has a position. Everything else it reports is
        /// backend chatter, which must not be dressed up as a diagnostic.
        private static final Pattern LOCATED = Pattern.compile("^(\\S+):(\\d+):(\\d+) (.*)$", Pattern.DOTALL);

        @Override
        public boolean isDebugEnabled() {
            return false;
        }

        @Override
        public void error(String message, Throwable throwable) {
            report("error", message);
            if (throwable != null) {
                throwable.printStackTrace();
            }
        }

        @Override
        public void warn(String message, Throwable throwable) {
            report("warning", message);
        }

        @Override
        public void info(String message) {
            note(message);
        }

        @Override
        public void debug(String message) {
            note(message);
        }

        @Override
        public void lifecycle(String message) {
            note(message);
        }

        /// Print one report in kotlinc's format when it carries a position.
        private void report(String severity, String message) {
            Matcher located = LOCATED.matcher(message);
            if (!located.matches()) {
                // No position: a message about the invocation rather than any
                // source. kotlinc writes those with its own `e:`/`w:` prefix,
                // which is the shape Kargo already parses for them.
                System.err.println(severity.charAt(0) + ": " + severity + ": " + message);
                return;
            }

            System.err.printf(
                    "%s:%s:%s: %s: %s%n",
                    localPath(located.group(1)),
                    located.group(2),
                    located.group(3),
                    severity,
                    located.group(4));
        }

        private void note(String message) {
            System.err.println("kargo-bta: " + message);
        }

        /// The API reports files as `file://` URLs; Kargo's diagnostics name
        /// paths, and an editor following one has to be able to open it.
        private static String localPath(String file) {
            if (!file.startsWith("file:")) {
                return file;
            }
            try {
                return Paths.get(URI.create(file)).toString();
            } catch (RuntimeException notAUrl) {
                return file;
            }
        }
    }
}
