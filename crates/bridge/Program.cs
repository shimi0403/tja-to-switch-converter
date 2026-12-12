// .NET 8 bridge: thin JSON-line wrapper around the game DLLs.
//
// DLL loading is lazy. Protocol handling, unknown-op errors, and `end`
// work before any game assembly is touched, so the bridge (and its
// --self-test) runs on a machine without the game installed. The first
// op that needs a game type triggers the bulk load below, in the same
// order as tja_to_switch.ps1:104-122 (BepInEx/core, BepInEx/interop,
// BepInEx/plugins/RF.TekaTeka), followed by explicit LoadFrom of
// tja2fumen.dll, RF.TekaTeka.dll, and SonicAudioLib.dll.
//
// Game root resolution order (first non-empty wins):
//   --game-root CLI arg, GAME_ROOT env var, per-request "game_root"
//   field (honoured only before binding), upward discovery of a
//   directory containing BepInEx (tja_to_switch_gui.ps1:65-70 heuristic).
using System.Collections;
using System.Diagnostics;
using System.Reflection;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Bridge;

public sealed class BridgeBindException : Exception
{
    public BridgeBindException(string message) : base(message) { }
}

// Faithful copy of TaikoSwitch.ConverterReflectContext from
// UnityFsHelper.cs (line ~930): reflection handles into tja2fumen.dll,
// RF.TekaTeka.dll (TjaAcbConvert), and SonicAudioLib.dll (CriTable).
public sealed class ConverterReflectContext
{
    public MethodInfo ParseTja { get; private set; }
    public MethodInfo ConvertTjaToFumen { get; private set; }
    public MethodInfo FixDkNoteTypesCourse { get; private set; }
    public MethodInfo GetFumenBytes { get; private set; }
    public MethodInfo GenerateCsv { get; private set; }
    public Type FumenCourseType { get; private set; }
    public byte[] TemplateAcbData { get; private set; }
    public MethodInfo OggToHca { get; private set; }
    public MethodInfo WavToHca { get; private set; }
    public MethodInfo Mp3ToHca { get; private set; }
    public MethodInfo PackAcb { get; private set; }
    public MethodInfo BuildCueName { get; private set; }
    public Type CriTableType { get; private set; }
    public MethodInfo CriTableLoad { get; private set; }
    public MethodInfo CriTableSave { get; private set; }
    public PropertyInfo CriTableRowsProp { get; private set; }
    public MethodInfo RowsGetItem { get; private set; }
    public MethodInfo RowSetItem { get; private set; }
    public PropertyInfo CriTableWriterSettingsProp { get; private set; }
    public object Adx2Settings { get; private set; }

    public static ConverterReflectContext Initialize(Assembly tja2fumenAsm, Assembly tekaAsm, Assembly sonicAsm)
    {
        const BindingFlags anyStatic = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static;
        var ctx = new ConverterReflectContext();

        var parsersType = tja2fumenAsm.GetType("tja2fumen.Parsers");
        ctx.ParseTja = parsersType.GetMethod("ParseTja", new[] { typeof(string) });

        var convType = tja2fumenAsm.GetType("tja2fumen.Converters");
        ctx.FumenCourseType = tja2fumenAsm.GetType("tja2fumen.FumenCourse");
        ctx.ConvertTjaToFumen = convType.GetMethod("ConvertTjaToFumen", anyStatic);
        ctx.FixDkNoteTypesCourse = convType.GetMethod("FixDkNoteTypesCourse", anyStatic);

        var writerType = tja2fumenAsm.GetType("tja2fumen.Writer");
        ctx.GetFumenBytes = writerType.GetMethod("getFumenBytes", anyStatic);

        var csvType = tja2fumenAsm.GetType("tja2fumen.FumenCSV");
        var listCourseType = typeof(List<>).MakeGenericType(ctx.FumenCourseType);
        ctx.GenerateCsv = csvType.GetMethod("GenerateCsv", new[] { listCourseType, typeof(string), typeof(string) });

        var filesType = tja2fumenAsm.GetType("tja2fumen.Files");
        var tmplProp = filesType.GetProperty("TemplateACBData", anyStatic);
        ctx.TemplateAcbData = tmplProp != null
            ? (byte[])tmplProp.GetValue(null, null)
            : (byte[])filesType.GetField("TemplateACBData", anyStatic).GetValue(null);

        var acbType = tekaAsm.GetType("TekaTeka.Utils.TjaAcbConvert");
        ctx.OggToHca = acbType.GetMethod("OggToHca", anyStatic);
        ctx.WavToHca = acbType.GetMethod("WavToHca", anyStatic);
        ctx.Mp3ToHca = acbType.GetMethod("Mp3ToHca", anyStatic);
        ctx.PackAcb = acbType.GetMethod("Pack", anyStatic);
        ctx.BuildCueName = acbType.GetMethod("BuildCueNameTable", anyStatic);

        ctx.CriTableType = sonicAsm.GetType("SonicAudioLib.CriMw.CriTable");
        ctx.CriTableLoad = ctx.CriTableType.GetMethod("Load", new[] { typeof(string) });
        ctx.CriTableSave = ctx.CriTableType.GetMethod("Save", Type.EmptyTypes);
        ctx.CriTableRowsProp = ctx.CriTableType.GetProperty("Rows");
        ctx.RowsGetItem = ctx.CriTableRowsProp.PropertyType.GetMethod("get_Item", new[] { typeof(int) });
        ctx.RowSetItem = ctx.RowsGetItem.ReturnType.GetMethod("set_Item", new[] { typeof(string), typeof(object) });
        ctx.CriTableWriterSettingsProp = ctx.CriTableType.GetProperty("WriterSettings");
        var wsType = sonicAsm.GetType("SonicAudioLib.CriMw.CriTableWriterSettings");
        var adxProp = wsType.GetProperty("Adx2Settings", anyStatic);
        ctx.Adx2Settings = adxProp != null
            ? adxProp.GetValue(null, null)
            : wsType.GetField("Adx2Settings", anyStatic).GetValue(null);

        return ctx;
    }
}

// Lazy binder for the game assemblies. Nothing here runs until an op
// actually needs a game type, and every failure is a BridgeBindException
// naming the missing assembly/path (the protocol layer turns it into
// {"ok":false,"error":"..."}; the bridge never crashes).
public sealed class GameBinder
{
    public static readonly object CriLock = new object();

    private readonly object _lock = new object();
    private readonly string _cliRoot;
    private string _requestRoot;
    private bool _bound;
    private MethodInfo _fromFile;
    private MethodInfo _murmurHash;
    private ConverterReflectContext _converter;
    private Assembly _tja2fumenAsm;
    private Assembly _tekaAsm;
    private Assembly _sonicAsm;
    private string _pluginDir;
    private string _tekaPath;

    public GameBinder(string cliRoot) => _cliRoot = cliRoot;

    public void SetRequestRoot(string root)
    {
        lock (_lock)
        {
            if (!_bound && !string.IsNullOrWhiteSpace(root))
                _requestRoot = root;
        }
    }

    public MethodInfo FromFileMethod
    {
        get { EnsureBound(); return _fromFile; }
    }

    public MethodInfo MurmurHashMethod
    {
        get
        {
            EnsureBound();
            if (_murmurHash == null)
                throw new BridgeBindException(
                    "missing method TekaTeka._3rdParty.MurmurHash2.Hash(byte[]) in " + _tekaPath);
            return _murmurHash;
        }
    }

    public ConverterReflectContext Converter
    {
        get { EnsureConverter(); return _converter; }
    }

    // Upward discovery, mirroring tja_to_switch_gui.ps1:65-70: from the
    // start directory walk up at most 4 levels looking for a directory
    // that contains BepInEx. Returns null when nothing is found.
    public static string DiscoverGameRoot()
    {
        foreach (var start in new[] { AppContext.BaseDirectory, Directory.GetCurrentDirectory() })
        {
            var dir = start;
            for (int up = 0; up < 4 && !string.IsNullOrEmpty(dir); up++)
            {
                if (Directory.Exists(Path.Combine(dir, "BepInEx")))
                    return dir;
                dir = Path.GetDirectoryName(dir);
            }
        }
        return null;
    }

    private string ResolveRoot()
    {
        if (!string.IsNullOrWhiteSpace(_cliRoot)) return _cliRoot;
        var env = Environment.GetEnvironmentVariable("GAME_ROOT");
        if (!string.IsNullOrWhiteSpace(env)) return env;
        if (!string.IsNullOrWhiteSpace(_requestRoot)) return _requestRoot;
        return DiscoverGameRoot();
    }

    private void EnsureBound()
    {
        lock (_lock)
        {
            if (_bound) return;

            try { Encoding.RegisterProvider(CodePagesEncodingProvider.Instance); } catch { }

            var root = ResolveRoot();
            if (root == null)
                throw new BridgeBindException(
                    "missing game assembly: RF.TekaTeka.dll (no GAME_ROOT configured " +
                    "and no BepInEx directory found upward from " + AppContext.BaseDirectory +
                    "; pass --game-root <path> or set GAME_ROOT)");

            // Bulk load, same order as tja_to_switch.ps1:104-110. Per-file
            // failures are swallowed, exactly like the script's catch {}.
            var bepCore = Path.Combine(root, "BepInEx", "core");
            var interopDir = Path.Combine(root, "BepInEx", "interop");
            _pluginDir = Path.Combine(root, "BepInEx", "plugins", "RF.TekaTeka");
            foreach (var d in new[] { bepCore, interopDir, _pluginDir })
            {
                if (!Directory.Exists(d)) continue;
                foreach (var dll in Directory.GetFiles(d, "*.dll"))
                {
                    try { Assembly.LoadFrom(dll); } catch { }
                }
            }

            string tja2fumenPath = Path.Combine(_pluginDir, "tja2fumen.dll");
            _tekaPath = Path.Combine(_pluginDir, "RF.TekaTeka.dll");
            string sonicPath = Path.Combine(_pluginDir, "SonicAudioLib.dll");
            var missing = new[] { tja2fumenPath, _tekaPath, sonicPath }
                .Where(p => !File.Exists(p)).ToList();
            if (missing.Count > 0)
                throw new BridgeBindException(
                    "missing game assembly: " + string.Join(", ", missing) +
                    " (GAME_ROOT='" + root + "')");

            Assembly LoadNamed(string path)
            {
                try { return Assembly.LoadFrom(path); }
                catch (Exception ex)
                {
                    throw new BridgeBindException(
                        "failed to load game assembly: " + path + ": " + Unwrap(ex).Message);
                }
            }

            _tja2fumenAsm = LoadNamed(tja2fumenPath);
            _tekaAsm = LoadNamed(_tekaPath);
            _sonicAsm = LoadNamed(sonicPath);

            // Costura attach shim, mirroring tja_to_switch.ps1:115-118.
            try
            {
                var costura = _tja2fumenAsm.GetType("Costura.AssemblyLoader");
                costura?.GetMethod("Attach",
                    BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static)
                    ?.Invoke(null, Array.Empty<object>());
            }
            catch { }

            const BindingFlags pubStatic = BindingFlags.Public | BindingFlags.Static;
            var infoType = _tekaAsm.GetType("TekaTeka.Utils.TjaSongInfo");
            if (infoType == null)
                throw new BridgeBindException(
                    "missing type TekaTeka.Utils.TjaSongInfo in " + _tekaPath);
            _fromFile = infoType.GetMethod("FromFile", pubStatic);
            if (_fromFile == null)
                throw new BridgeBindException(
                    "missing method TekaTeka.Utils.TjaSongInfo.FromFile in " + _tekaPath);

            // MurmurHash2 is optional (diagnostic compute_hash only);
            // tja_to_switch_gui.ps1:104-107 binds it the same way.
            try
            {
                var mhType = _tekaAsm.GetType("TekaTeka._3rdParty.MurmurHash2");
                _murmurHash = mhType?.GetMethod("Hash", pubStatic, null, new[] { typeof(byte[]) }, null);
            }
            catch { _murmurHash = null; }

            _bound = true;
        }
    }

    private void EnsureConverter()
    {
        lock (_lock)
        {
            if (_converter != null) return;
            EnsureBound();
            try
            {
                _converter = ConverterReflectContext.Initialize(_tja2fumenAsm, _tekaAsm, _sonicAsm);
            }
            catch (Exception ex)
            {
                throw new BridgeBindException(
                    "failed to bind converter methods in tja2fumen.dll / RF.TekaTeka.dll / " +
                    "SonicAudioLib.dll under '" + _pluginDir + "': " + Unwrap(ex).Message);
            }
            if (_converter.ParseTja == null || _converter.CriTableType == null || _converter.TemplateAcbData == null)
                throw new BridgeBindException(
                    "failed to bind converter methods in tja2fumen.dll / RF.TekaTeka.dll / " +
                    "SonicAudioLib.dll under '" + _pluginDir + "': missing member (see UnityFsHelper.cs ConverterReflectContext)");
        }
    }

    public static Exception Unwrap(Exception ex) =>
        ex is TargetInvocationException && ex.InnerException != null ? ex.InnerException : ex;

    // Port of ParallelSongConverter.GetMemberValue (UnityFsHelper.cs).
    public static object GetMemberValue(object obj, string name)
    {
        if (obj == null) return null;
        var t = obj.GetType();
        var f = t.GetField(name, BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance);
        if (f != null) return f.GetValue(obj);
        var p = t.GetProperty(name, BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance);
        if (p != null) return p.GetValue(obj, null);
        throw new MissingMemberException(t.FullName, name);
    }

    // Port of ParallelSongConverter.UpdateAcbCueName (UnityFsHelper.cs),
    // including the CriLock around the CriTable load/save.
    public static byte[] UpdateAcbCueName(ConverterReflectContext ctx, string acbPath, string cueName)
    {
        lock (CriLock)
        {
            object tbl = Activator.CreateInstance(ctx.CriTableType);
            ctx.CriTableLoad.Invoke(tbl, new object[] { acbPath });
            object cueBytes = ctx.BuildCueName.Invoke(null, new object[] { cueName });
            object rows = ctx.CriTableRowsProp.GetValue(tbl, null);
            object row0 = ctx.RowsGetItem.Invoke(rows, new object[] { 0 });
            ctx.RowSetItem.Invoke(row0, new object[] { "CueNameTable", cueBytes });
            ctx.CriTableWriterSettingsProp.SetValue(tbl, ctx.Adx2Settings, null);
            return (byte[])ctx.CriTableSave.Invoke(tbl, null);
        }
    }

    // Port of ParallelSongConverter.ConvertAudioToAcbBytes (UnityFsHelper.cs).
    public static byte[] ConvertAudioToAcbBytes(
        ConverterReflectContext ctx, string wavePath, string cueName,
        bool isPreview, int offsetMs, string songWorkDir)
    {
        string ext = (Path.GetExtension(wavePath) ?? "").ToLowerInvariant();
        MethodInfo encodeMethod;
        if (ext == ".wav") encodeMethod = ctx.WavToHca;
        else if (ext == ".ogg") encodeMethod = ctx.OggToHca;
        else if (ext == ".mp3") encodeMethod = ctx.Mp3ToHca;
        else throw new NotSupportedException("Unsupported audio extension: " + ext);

        object hcaWav = encodeMethod.Invoke(null, new object[] { wavePath, isPreview, offsetMs });
        byte[] hcaData = (byte[])GetMemberValue(hcaWav, "Data");
        int msDuration = (int)GetMemberValue(hcaWav, "MsDuration");

        Directory.CreateDirectory(songWorkDir);
        string tmpAcb = Path.Combine(songWorkDir, "_tmp_" + cueName + ".acb");
        string tmpHca = Path.Combine(songWorkDir, "00000.hca");
        try
        {
            File.WriteAllBytes(tmpAcb, ctx.TemplateAcbData);
            File.WriteAllBytes(tmpHca, hcaData);
            lock (CriLock)
            {
                ctx.PackAcb.Invoke(null, new object[] { tmpAcb, cueName, songWorkDir, msDuration });
            }
            return File.ReadAllBytes(tmpAcb);
        }
        finally
        {
            if (File.Exists(tmpAcb)) File.Delete(tmpAcb);
            if (File.Exists(tmpHca)) File.Delete(tmpHca);
        }
    }
}

public static class Program
{
    public static int Main(string[] args)
    {
        if (args.Contains("--self-test"))
            return SelfTest.Run();

        string cliRoot = null;
        for (int i = 0; i < args.Length; i++)
        {
            if (args[i] == "--game-root" && i + 1 < args.Length) cliRoot = args[++i];
            else if (args[i].StartsWith("--game-root=", StringComparison.Ordinal))
                cliRoot = args[i].Substring("--game-root=".Length);
            else if (args[i] == "--help" || args[i] == "-h")
            {
                Console.Error.WriteLine(
                    "usage: dotnet Bridge.dll [--game-root <GAME_ROOT>] [--self-test]\n" +
                    "Speaks newline-delimited JSON on stdin/stdout. GAME_ROOT may also come\n" +
                    "from the GAME_ROOT environment variable or upward BepInEx discovery.");
                return 0;
            }
        }

        try { Console.InputEncoding = new UTF8Encoding(false); } catch { }
        try { Console.OutputEncoding = new UTF8Encoding(false); } catch { }

        // Game DLLs write diagnostics to managed Console.Out (e.g.
        // tja2fumen's "SCOREINIT split: ..." lines), which would
        // corrupt the NDJSON protocol. Keep the captured stdout
        // writer for the protocol and redirect managed Console.Out
        // to stderr. This does not cover native stdout writes,
        // Console.OpenStandardOutput(), or child processes inheriting
        // stdout — those would still bypass the redirect.
        TextWriter protocolOut = Console.Out;
        Console.SetOut(Console.Error);

        var binder = new GameBinder(cliRoot);
        return BridgeProtocol.Run(Console.In, protocolOut, binder);
    }
}

// --self-test: spawns this same assembly as a child process and drives
// the real stdin/stdout protocol, so the checks cover the exact bytes
// Rust will see. Needs no game DLLs: when no game root with the plugin
// DLLs is reachable, the pre_scan / DLL-op assertions check the error
// path (ok:false naming the missing assembly) instead of the real hash.
public static class SelfTest
{
    private const string SyntheticTja =
        "TITLE:Bridge Self Test\n" +
        "TITLEEN:Bridge Self Test EN\n" +
        "SUBTITLE:-- self test\n" +
        "WAVE:bridge.wav\n" +
        "SONGDELAY:0\n" +
        "DEMOSTART:0\n" +
        "COURSE:Oni\n" +
        "LEVEL:5\n" +
        "BALLOON:10\n" +
        "SCOREINIT:1000\n" +
        "SCOREDIFF:1000\n" +
        "#START\n" +
        "70008000,\n" +
        "#END\n";

    public static int Run()
    {
        var results = new List<(string Name, bool Pass, string Detail)>();
        void Check(string name, bool pass, string detail) => results.Add((name, pass, detail));

        string tmpRoot = Path.Combine(Path.GetTempPath(), "bridge-selftest-" + Guid.NewGuid().ToString("N"));
        string emptyGameRoot = Path.Combine(tmpRoot, "empty-game-root");
        string tjaPath = Path.Combine(tmpRoot, "bridge-test.tja");
        Process child = null;
        int exitCode = -1;

        try
        {
            Directory.CreateDirectory(emptyGameRoot);
            File.WriteAllText(tjaPath, SyntheticTja, new UTF8Encoding(false));

            string discovered = GameBinder.DiscoverGameRoot();
            string pluginDir = discovered != null
                ? Path.Combine(discovered, "BepInEx", "plugins", "RF.TekaTeka") : null;
            bool dllsPresent = pluginDir != null
                && File.Exists(Path.Combine(pluginDir, "RF.TekaTeka.dll"))
                && File.Exists(Path.Combine(pluginDir, "tja2fumen.dll"))
                && File.Exists(Path.Combine(pluginDir, "SonicAudioLib.dll"));
            string childGameRoot = dllsPresent ? discovered : emptyGameRoot;

            var psi = new ProcessStartInfo
            {
                FileName = "dotnet",
                Arguments = "\"" + Assembly.GetExecutingAssembly().Location + "\"",
                RedirectStandardInput = true,
                RedirectStandardOutput = true,
                RedirectStandardError = true,
                UseShellExecute = false,
                CreateNoWindow = true,
                StandardInputEncoding = new UTF8Encoding(false),
                StandardOutputEncoding = new UTF8Encoding(false),
            };
            psi.Environment["GAME_ROOT"] = childGameRoot;
            child = Process.Start(psi);
            child.BeginErrorReadLine();

            string Send(string line)
            {
                child.StandardInput.WriteLine(line);
                child.StandardInput.Flush();
                var read = child.StandardOutput.ReadLineAsync();
                if (Task.WhenAny(read, Task.Delay(TimeSpan.FromSeconds(30))).Result != read)
                    throw new TimeoutException("no response line within 30s for: " + line);
                return read.Result;
            }

            JsonElement Parse(string line)
            {
                if (line == null) throw new InvalidOperationException("child closed stdout (no response line)");
                return JsonDocument.Parse(line).RootElement.Clone();
            }

            string J(JsonElement e, string prop) =>
                e.ValueKind == JsonValueKind.Object && e.TryGetProperty(prop, out var v) ? v.ToString() : "";

            // Assertion 2 (brief order): unknown op -> ok:false, process survives.
            try
            {
                var r = Parse(Send("{\"id\":2,\"op\":\"bogus\"}"));
                bool ok = r.TryGetProperty("id", out var idEl) && idEl.GetInt64() == 2
                    && r.TryGetProperty("ok", out var okEl) && !okEl.GetBoolean()
                    && J(r, "error").Contains("bogus", StringComparison.OrdinalIgnoreCase);
                Check("unknown op returns ok:false", ok, "response: " + r);
            }
            catch (Exception ex) { Check("unknown op returns ok:false", false, ex.Message); }

            // Extra: malformed line -> ok:false, loop survives.
            try
            {
                var r = Parse(Send("not json"));
                bool ok = r.TryGetProperty("ok", out var okEl) && !okEl.GetBoolean();
                Check("malformed line returns ok:false", ok, "response: " + r);
            }
            catch (Exception ex) { Check("malformed line returns ok:false", false, ex.Message); }

            // Assertion 1: pre_scan on synthetic TJA (real hash with DLLs,
            // missing-DLL error without).
            try
            {
                string req = "{\"id\":1,\"op\":\"pre_scan\",\"paths\":[" +
                    JsonSerializer.Serialize(tjaPath) + "]}";
                var r = Parse(Send(req));
                if (dllsPresent)
                {
                    uint hash = 0;
                    bool ok = r.TryGetProperty("ok", out var okEl) && okEl.GetBoolean()
                        && r.TryGetProperty("items", out var items) && items.GetArrayLength() == 1
                        && items[0].TryGetProperty("file_hash", out var hashEl)
                        && hashEl.ValueKind == JsonValueKind.Number
                        && hashEl.TryGetUInt32(out hash);
                    string detail = ok
                        ? "file_hash=" + hash + " formatted=tja" + hash.ToString("x8")
                        : "response: " + r;
                    Check("pre_scan returns file_hash for synthetic TJA", ok, detail);
                }
                else
                {
                    bool ok = r.TryGetProperty("ok", out var okEl) && !okEl.GetBoolean()
                        && J(r, "error").Contains("RF.TekaTeka.dll", StringComparison.Ordinal);
                    Check("pre_scan returns file_hash for synthetic TJA", ok,
                        "no game DLLs reachable (GAME_ROOT=" + childGameRoot +
                        "); asserting missing-DLL error path. response: " + r);
                }
            }
            catch (Exception ex) { Check("pre_scan returns file_hash for synthetic TJA", false, ex.Message); }

            // Assertion 3: empty plugin dir -> errors naming the missing DLL.
            var dllOps = new (string Name, string Req)[]
            {
                ("compute_hash", "{\"id\":10,\"op\":\"compute_hash\",\"path\":" + JsonSerializer.Serialize(tjaPath) + "}"),
                ("convert_audio", "{\"id\":11,\"op\":\"convert_audio\",\"wave_path\":" +
                    JsonSerializer.Serialize(Path.Combine(tmpRoot, "x.wav")) +
                    ",\"cue_name\":\"SONG_X\",\"work_dir\":" + JsonSerializer.Serialize(tmpRoot) + "}"),
                ("patch_acb_cue", "{\"id\":12,\"op\":\"patch_acb_cue\",\"acb_path\":" +
                    JsonSerializer.Serialize(Path.Combine(tmpRoot, "x.acb")) + ",\"cue_name\":\"SONG_X\"}"),
                ("convert_song", "{\"id\":13,\"op\":\"convert_song\",\"items\":[{\"tja_path\":" +
                    JsonSerializer.Serialize(tjaPath) + ",\"wave_path\":" +
                    JsonSerializer.Serialize(Path.Combine(tmpRoot, "x.wav")) +
                    ",\"song_id\":\"tjatest\",\"song_file_name\":\"SONG_TJATEST\"}]}"),
            };
            foreach (var (opName, req) in dllOps)
            {
                try
                {
                    var r = Parse(Send(req));
                    bool ok;
                    string detail;
                    if (dllsPresent)
                    {
                        // With real DLLs these dummy inputs may legitimately
                        // succeed or fail per-file; only require a sane
                        // response (and a numeric hash for compute_hash).
                        ok = r.TryGetProperty("ok", out var okEl)
                            && (!okEl.GetBoolean()
                                || opName != "compute_hash"
                                || (r.TryGetProperty("hash", out var h) && h.ValueKind == JsonValueKind.Number));
                        detail = "DLLs bound; response shape checked. response: " + r;
                    }
                    else
                    {
                        ok = r.TryGetProperty("ok", out var okEl) && !okEl.GetBoolean()
                            && J(r, "error").Contains("RF.TekaTeka.dll", StringComparison.Ordinal);
                        detail = "response: " + r;
                    }
                    Check("empty plugin dir: " + opName + " names missing DLL", ok, detail);
                }
                catch (Exception ex)
                {
                    Check("empty plugin dir: " + opName + " names missing DLL", false, ex.Message);
                }
            }

            // Regression (fix round 1): Ok() must serialize a payload whose
            // child nodes already have a parent (JsonValue/JsonArray inside
            // the payload JsonObject). Reparenting them into a new object
            // throws "The node already has a parent", which silently turned
            // every success response into ok:false. Exercised in-process so
            // it runs with no game DLLs. (The Step 5 hash pin — 305441741
            // formats to tja1234abcd — stays documented in README/contract
            // for Task 3; this payload reuses that value as a field.)
            try
            {
                var payload = new JsonObject
                {
                    ["items"] = new JsonArray(new JsonObject
                    {
                        ["path"] = "synthetic.tja",
                        ["file_hash"] = JsonValue.Create(305441741u),
                    }),
                    ["size"] = JsonValue.Create(3L),
                };
                string line = BridgeProtocol.Ok(42, payload);
                var r = JsonDocument.Parse(line).RootElement.Clone();
                bool ok = r.TryGetProperty("id", out var idEl) && idEl.GetInt64() == 42
                    && r.TryGetProperty("ok", out var okEl) && okEl.GetBoolean()
                    && r.TryGetProperty("items", out var items) && items.GetArrayLength() == 1
                    && items[0].TryGetProperty("file_hash", out var hashEl) && hashEl.GetUInt32() == 305441741u
                    && r.TryGetProperty("size", out var sizeEl) && sizeEl.GetInt64() == 3L;
                Check("Ok() success response without DLLs (reparenting regression)", ok,
                    "response: " + line);
            }
            catch (Exception ex)
            {
                Check("Ok() success response without DLLs (reparenting regression)", false, ex.Message);
            }

            // Assertion 4: end exits 0.
            try
            {
                child.StandardInput.WriteLine("{\"id\":99,\"op\":\"end\"}");
                child.StandardInput.Flush();
                bool exited = child.WaitForExit(15000);
                if (exited) exitCode = child.ExitCode;
                Check("end exits with code 0", exited && exitCode == 0,
                    exited ? "exit_code=" + exitCode : "child did not exit within 15s");
            }
            catch (Exception ex) { Check("end exits with code 0", false, ex.Message); }
        }
        catch (Exception ex)
        {
            Check("self-test setup", false, ex.ToString());
        }
        finally
        {
            try { if (child != null && !child.HasExited) child.Kill(true); } catch { }
            try { if (Directory.Exists(tmpRoot)) Directory.Delete(tmpRoot, true); } catch { }
        }

        foreach (var (name, pass, detail) in results)
            Console.WriteLine((pass ? "PASS " : "FAIL ") + name + ": " + detail);
        int passed = results.Count(r => r.Pass);
        Console.WriteLine("self-test: " + passed + "/" + results.Count + " passed");
        return passed == results.Count && results.Count > 0 ? 0 : 1;
    }
}
