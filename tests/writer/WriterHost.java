// Headless UNO test bridge. The caller owns the process, profile and deadlines.
import com.sun.star.beans.PropertyValue;
import com.sun.star.bridge.UnoUrlResolver;
import com.sun.star.comp.helper.Bootstrap;
import com.sun.star.connection.NoConnectException;
import com.sun.star.container.XNameAccess;
import com.sun.star.container.XNamed;
import com.sun.star.document.MacroExecMode;
import com.sun.star.document.UpdateDocMode;
import com.sun.star.frame.XComponentLoader;
import com.sun.star.frame.XDesktop;
import com.sun.star.frame.XStorable;
import com.sun.star.lang.XMultiServiceFactory;
import com.sun.star.text.ControlCharacter;
import com.sun.star.text.XReferenceMarksSupplier;
import com.sun.star.text.XTextContent;
import com.sun.star.text.XTextDocument;
import com.sun.star.uno.UnoRuntime;
import com.sun.star.uno.XComponentContext;
import com.sun.star.util.PathSubstitution;
import com.sun.star.util.XCloseable;
import java.io.BufferedReader;
import java.io.EOFException;
import java.io.InputStreamReader;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Base64;
import java.util.Objects;

final class WriterHost {
    private final XTextDocument doc;
    private final Path path;

    private static <T> T as(Class<T> type, Object value) {
        return Objects.requireNonNull(UnoRuntime.queryInterface(type, value), type.getName());
    }

    private static PropertyValue property(String name, Object value) {
        PropertyValue p = new PropertyValue();
        p.Name = name;
        p.Value = value;
        return p;
    }

    private static XDesktop connect(int port, Path parent) throws Exception {
        var resolver = UnoUrlResolver.create(Bootstrap.createInitialComponentContext(null));
        String url = "uno:socket,host=127.0.0.1,port=" + port + ";urp;StarOffice.ComponentContext";
        // Retry startup only. Never replay a document operation on an uncertain result.
        for (int attempt = 0; ; attempt++) {
            XComponentContext context;
            try {
                context = as(XComponentContext.class, resolver.resolve(url));
            } catch (NoConnectException e) {
                if (attempt >= 80) throw e;
                Thread.sleep(100);
                continue;
            }
            String user = PathSubstitution.create(context).substituteVariables("$(user)", true);
            if (!Files.isSameFile(Path.of(URI.create(user)), parent.resolve("profile/user"))) {
                throw new IllegalStateException("Unexpected Writer profile");
            }
            var desktop = as(XDesktop.class, context.getServiceManager()
                    .createInstanceWithContext("com.sun.star.frame.Desktop", context));
            if (desktop.getComponents().hasElements()) {
                throw new IllegalStateException("Writer is not empty");
            }
            return desktop;
        }
    }

    private WriterHost(XDesktop desktop, Path path, boolean reopen) throws Exception {
        this.path = path;
        var options = new PropertyValue[] {
            property("Hidden", true),
            property("MacroExecutionMode", MacroExecMode.NEVER_EXECUTE),
            property("UpdateDocMode", UpdateDocMode.NO_UPDATE),
            property("ReadOnly", reopen)
        };
        String uri = reopen ? path.toUri().toString() : "private:factory/swriter";
        doc = as(XTextDocument.class, as(XComponentLoader.class, desktop)
                .loadComponentFromURL(uri, "_blank", 0, options));
    }

    private XNameAccess marks() {
        return as(XReferenceMarksSupplier.class, doc).getReferenceMarks();
    }

    // One reference range per paragraph. LF stays inside that range as a
    // Writer soft break, including between entries of the bibliography.
    private void put(String name, String value) throws Exception {
        if (!name.matches("scrinium-(cite-[1-9][0-9]*|bibliography)")
                || value.isEmpty() || value.contains("\r")) {
            throw new IllegalArgumentException("Invalid reference mark");
        }
        // Suspend layout only while replacing the text and its mark.
        // Writer can otherwise refresh a partially updated mixed-script range.
        doc.lockControllers();
        try {
            replaceRange(name, value);
        } finally {
            doc.unlockControllers();
        }
    }

    private void replaceRange(String name, String value) throws Exception {
        var text = doc.getText();
        var marks = marks();
        var cursor = text.createTextCursor();
        if (marks.hasByName(name)) {
            var old = as(XTextContent.class, marks.getByName(name));
            // Preserve the range before detaching its old marker. Reinsert
            // even an unchanged value so both refreshes exercise Writer.
            cursor.gotoRange(old.getAnchor().getStart(), false);
            cursor.gotoRange(old.getAnchor().getEnd(), true);
            text.removeTextContent(old);
        } else {
            if (!text.getString().isEmpty()) {
                text.insertControlCharacter(text.getEnd(), ControlCharacter.PARAGRAPH_BREAK, false);
            }
            cursor.gotoEnd(false);
        }
        cursor.setString(value);
        var mark = as(XMultiServiceFactory.class, doc)
                .createInstance("com.sun.star.text.ReferenceMark");
        as(XNamed.class, mark).setName(name);
        text.insertTextContent(cursor, as(XTextContent.class, mark), true);
    }

    private static String encode(String value) {
        return Base64.getEncoder().encodeToString(value.getBytes(StandardCharsets.UTF_8));
    }

    private String state() throws Exception {
        var output = new StringBuilder("STATE\t").append(encode(doc.getText().getString()));
        var marks = marks();
        for (var name : marks.getElementNames()) {
            var mark = as(XTextContent.class, marks.getByName(name));
            output.append('\t').append(name).append('\t').append(encode(mark.getAnchor().getString()));
        }
        return output.toString();
    }

    private void serve(boolean reopen) throws Exception {
        var input = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.US_ASCII));
        System.out.println("READY");
        for (String line; (line = input.readLine()) != null; ) {
            if (line.equals("CLOSE")) return;
            if (line.equals("READ")) {
                System.out.println(state());
                continue;
            }
            if (reopen) throw new IllegalStateException("Reopened fixture is read only");
            if (line.equals("SAVE")) {
                as(XStorable.class, doc).storeAsURL(path.toUri().toString(), new PropertyValue[] {
                    property("FilterName", "writer8"), property("Overwrite", false)
                });
            } else {
                String[] fields = line.split("\t", -1);
                if (fields.length != 3 || !fields[0].equals("PUT")) {
                    throw new IllegalArgumentException("Unexpected Writer command");
                }
                put(fields[1], new String(Base64.getDecoder().decode(fields[2]), StandardCharsets.UTF_8));
            }
            System.out.println("OK");
        }
        throw new EOFException("Writer session interrupted");
    }

    private static void run(String[] args) throws Exception {
        Path path = Path.of(args[1]);
        boolean reopen = args[2].equals("reopen");
        if (!path.isAbsolute() || (!reopen && !args[2].equals("new"))
                || Files.isSymbolicLink(path) || Files.exists(path) != reopen) {
            throw new IllegalArgumentException("Invalid test fixture");
        }
        var desktop = connect(Integer.parseInt(args[0]), path.getParent());
        try {
            var host = new WriterHost(desktop, path, reopen);
            try {
                host.serve(reopen);
            } finally {
                as(XCloseable.class, host.doc).close(true);
            }
        } finally {
            if (!desktop.terminate()) throw new IllegalStateException("Writer refused to exit");
        }
        System.out.println("OK");
    }

    public static void main(String[] args) {
        // The Java UNO bridge can leave transport threads alive after termination.
        try {
            run(args);
            System.exit(0);
        } catch (Exception e) {
            e.printStackTrace(System.err);
            System.exit(1);
        }
    }
}
