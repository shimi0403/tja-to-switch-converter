// .NET 8 bridge: thin JSON-line wrapper around tja2fumen.dll.
//
// DLL loading is lazy. Protocol handling, unknown-op errors, and `end`
// work before any assembly is touched, so the bridge (and its
// --self-test) runs without tja2fumen.dll. The first op that needs
// tja2fumen loads only tja2fumen.dll and attaches its Costura-embedded
// dependencies (SonicAudioLib, NAudio, NVorbis, VGAudio, Ude).
//
// tja2fumen.dll resolution order (first match wins):
//   1. TJA2FUMEN_DLL env var (exact file path)
//   2. Explicit root (--game-root, GAME_ROOT env, per-request game_root):
//      <root>/tja2fumen.dll, then <root>/BepInEx/plugins/RF.TekaTeka/tja2fumen.dll
//   3. Auto-discovery: <AppBase>/tja2fumen.dll, then upward walk (max 4 levels
//      from AppBase and cwd) checking <dir>/tja2fumen.dll and
//      <dir>/BepInEx/plugins/RF.TekaTeka/tja2fumen.dll.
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

public static class MurmurHash2
{
    private const uint M = 0x5bd1e995u;
    private const int R = 24;
    private const uint DefaultSeed = 0xc58f1a7au;

    public static uint Hash(byte[] data, uint seed = DefaultSeed)
    {
        if (data == null || data.Length == 0) return 0;
        int len = data.Length;
        uint h = seed ^ (uint)len;
        int idx = 0;
        int rem = len;
        while (rem >= 4)
        {
            uint k = BitConverter.ToUInt32(data, idx);
            k *= M;
            k ^= k >> R;
            k *= M;
            h *= M;
            h ^= k;
            idx += 4;
            rem -= 4;
        }
        switch (rem)
        {
            case 3:
                h ^= (uint)data[idx + 2] << 16;
                goto case 2;
            case 2:
                h ^= (uint)data[idx + 1] << 8;
                goto case 1;
            case 1:
                h ^= data[idx];
                h *= M;
                break;
        }
        h ^= h >> 13;
        h *= M;
        h ^= h >> 15;
        return h;
    }
}

// Reflection handles into tja2fumen.dll and its Costura-embedded
// SonicAudioLib.dll (CriTable / TJAConvert / Parsers / Converters / Writer).
public sealed class ConverterReflectContext
{
    private static readonly string[] DefaultCourseNames = { "Easy", "Normal", "Hard", "Oni", "Ura" };

    public MethodInfo ParseTja { get; private set; }
    public MethodInfo ConvertTjaToFumen { get; private set; }
    public MethodInfo FixDkNoteTypesCourse { get; private set; }
    public MethodInfo GetFumenBytes { get; private set; }
    public MethodInfo GenerateCsv { get; private set; }
    public Type FumenCourseType { get; private set; }
    public byte[] TemplateAcbData { get; private set; }
    public string[] CourseNames { get; private set; }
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

    public static ConverterReflectContext Initialize(Assembly tja2fumenAsm)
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

        var constType = tja2fumenAsm.GetType("tja2fumen.Constants");
        var cnField = constType?.GetField("COURSE_NAMES", anyStatic);
        ctx.CourseNames = (cnField?.GetValue(null) as IEnumerable<string>)?.ToArray() ?? DefaultCourseNames;

        var acbType = tja2fumenAsm.GetType("tja2fumen.TJAConvert");
        ctx.OggToHca = acbType.GetMethod("OggToHca", anyStatic);
        ctx.WavToHca = acbType.GetMethod("WavToHca", anyStatic);
        ctx.Mp3ToHca = acbType.GetMethod("Mp3ToHca", anyStatic);
        ctx.PackAcb = acbType.GetMethod("Pack", anyStatic);
        ctx.BuildCueName = acbType.GetMethod("BuildCueNameTable", anyStatic);

        ctx.CriTableType = Type.GetType("SonicAudioLib.CriMw.CriTable, SonicAudioLib", throwOnError: true);
        ctx.CriTableLoad = ctx.CriTableType.GetMethod("Load", new[] { typeof(string) });
        ctx.CriTableSave = ctx.CriTableType.GetMethod("Save", Type.EmptyTypes);
        ctx.CriTableRowsProp = ctx.CriTableType.GetProperty("Rows");
        ctx.RowsGetItem = ctx.CriTableRowsProp.PropertyType.GetMethod("get_Item", new[] { typeof(int) });
        ctx.RowSetItem = ctx.RowsGetItem.ReturnType.GetMethod("set_Item", new[] { typeof(string), typeof(object) });
        ctx.CriTableWriterSettingsProp = ctx.CriTableType.GetProperty("WriterSettings");
        var wsType = Type.GetType("SonicAudioLib.CriMw.CriTableWriterSettings, SonicAudioLib", throwOnError: true);
        var adxProp = wsType.GetProperty("Adx2Settings", anyStatic);
        ctx.Adx2Settings = adxProp != null
            ? adxProp.GetValue(null, null)
            : wsType.GetField("Adx2Settings", anyStatic).GetValue(null);

        return ctx;
    }
}

// Lazy binder for tja2fumen.dll. Nothing here runs until an op
// actually needs tja2fumen, and every failure is a BridgeBindException
// naming the missing assembly/path (the protocol layer turns it into
// {"ok":false,"error":"..."}; the bridge never crashes).
public sealed class GameBinder
{
    public static readonly object CriLock = new object();

    private readonly object _lock = new object();
    private readonly string _cliRoot;
    private string _requestRoot;
    private ConverterReflectContext _converter;
    private Assembly _tja2fumenAsm;
    private string _tja2fumenPath;

    public GameBinder(string cliRoot) => _cliRoot = cliRoot;

    public void SetRequestRoot(string root)
    {
        lock (_lock)
        {
            if (_converter == null && !string.IsNullOrWhiteSpace(root))
                _requestRoot = root;
        }
    }

    public ConverterReflectContext Converter
    {
        get { EnsureConverter(); return _converter; }
    }

    private static string FindTja2FumenInRoot(string root)
    {
        if (string.IsNullOrEmpty(root)) return null;
        string direct = Path.Combine(root, "tja2fumen.dll");
        if (File.Exists(direct)) return direct;
        string plugin = Path.Combine(root, "BepInEx", "plugins", "RF.TekaTeka", "tja2fumen.dll");
        if (File.Exists(plugin)) return plugin;
        return null;
    }

    public static string DiscoverTja2FumenPath()
    {
        string exeDirect = Path.Combine(AppContext.BaseDirectory, "tja2fumen.dll");
        if (File.Exists(exeDirect)) return exeDirect;
        foreach (var start in new[] { AppContext.BaseDirectory, Directory.GetCurrentDirectory() })
        {
            var dir = start;
            for (int up = 0; up < 4 && !string.IsNullOrEmpty(dir); up++)
            {
                string found = FindTja2FumenInRoot(dir);
                if (found != null) return found;
                dir = Path.GetDirectoryName(dir);
            }
        }
        return null;
    }

    private string ResolveExplicitRoot()
    {
        if (!string.IsNullOrWhiteSpace(_cliRoot)) return _cliRoot;
        var env = Environment.GetEnvironmentVariable("GAME_ROOT");
        if (!string.IsNullOrWhiteSpace(env)) return env;
        if (!string.IsNullOrWhiteSpace(_requestRoot)) return _requestRoot;
        return null;
    }

    private string ResolveTja2FumenPath()
    {
        var envDll = Environment.GetEnvironmentVariable("TJA2FUMEN_DLL");
        if (!string.IsNullOrWhiteSpace(envDll))
        {
            if (!File.Exists(envDll))
                throw new BridgeBindException("missing assembly: " + envDll + " (from TJA2FUMEN_DLL)");
            return envDll;
        }
        var explicitRoot = ResolveExplicitRoot();
        if (explicitRoot != null)
        {
            string found = FindTja2FumenInRoot(explicitRoot);
            if (found != null) return found;
            throw new BridgeBindException(
                "missing assembly: tja2fumen.dll (searched under '" + explicitRoot + "')");
        }
        string discovered = DiscoverTja2FumenPath();
        if (discovered == null)
            throw new BridgeBindException(
                "missing assembly: tja2fumen.dll (place tja2fumen.dll next to Bridge.exe, " +
                "pass --game-root <path>, or set TJA2FUMEN_DLL / GAME_ROOT)");
        return discovered;
    }

    private void EnsureConverter()
    {
        lock (_lock)
        {
            if (_converter != null) return;

            try { Encoding.RegisterProvider(CodePagesEncodingProvider.Instance); } catch { }

            _tja2fumenPath = ResolveTja2FumenPath();
            try
            {
                _tja2fumenAsm = Assembly.LoadFrom(_tja2fumenPath);
            }
            catch (Exception ex)
            {
                throw new BridgeBindException(
                    "failed to load assembly: " + _tja2fumenPath + ": " + Unwrap(ex).Message);
            }

            try
            {
                var costura = _tja2fumenAsm.GetType("Costura.AssemblyLoader");
                costura?.GetMethod("Attach",
                    BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static)
                    ?.Invoke(null, Array.Empty<object>());
            }
            catch { }

            try
            {
                _converter = ConverterReflectContext.Initialize(_tja2fumenAsm);
            }
            catch (Exception ex)
            {
                throw new BridgeBindException(
                    "failed to bind converter methods in " + _tja2fumenPath + ": " + Unwrap(ex).Message);
            }
            if (_converter.ParseTja == null || _converter.CriTableType == null || _converter.TemplateAcbData == null)
                throw new BridgeBindException(
                    "failed to bind converter methods in " + _tja2fumenPath + ": missing member");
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
                    "usage: Bridge.exe [--game-root <ROOT>] [--self-test]\n" +
                    "Speaks newline-delimited JSON on stdin/stdout. tja2fumen.dll may also\n" +
                    "come from TJA2FUMEN_DLL, GAME_ROOT, or next to Bridge.exe.");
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
        "BPM:120\n" +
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

            string discoveredDll = GameBinder.DiscoverTja2FumenPath();
            bool dllsPresent = discoveredDll != null;
            string childGameRoot = dllsPresent ? Path.GetDirectoryName(discoveredDll) : emptyGameRoot;

            // Pinned MurmurHash2 vectors (in-process, matches TekaTeka._3rdParty.MurmurHash2).
            try
            {
                var vectors = new (string Input, uint Expected)[]
                {
                    ("", 0x00000000u),
                    ("a", 0x4c6f6723u),
                    ("ab", 0x2f6c1130u),
                    ("abc", 0x2a57c006u),
                    ("abcd", 0x329f594au),
                    ("abcde", 0xfcdb5494u),
                    ("hello world", 0xfa1523c6u),
                };
                bool allMatch = true;
                string mismatch = "";
                foreach (var (inp, exp) in vectors)
                {
                    uint got = MurmurHash2.Hash(Encoding.UTF8.GetBytes(inp));
                    if (got != exp)
                    {
                        allMatch = false;
                        mismatch = $"'{inp}': got 0x{got:x8}, expected 0x{exp:x8}";
                        break;
                    }
                }
                Check("MurmurHash2 matches all 7 pinned vectors", allMatch,
                    allMatch ? "all 7 vectors matched" : mismatch);
            }
            catch (Exception ex) { Check("MurmurHash2 matches all 7 pinned vectors", false, ex.Message); }

            string procPath = Environment.ProcessPath;
            bool isDotnetHost = procPath != null &&
                Path.GetFileNameWithoutExtension(procPath).Equals("dotnet", StringComparison.OrdinalIgnoreCase);
            var psi = new ProcessStartInfo
            {
                FileName = isDotnetHost ? procPath : (procPath ?? "dotnet"),
                Arguments = isDotnetHost ? "\"" + Path.Combine(AppContext.BaseDirectory, "Bridge.dll") + "\"" : "",
                RedirectStandardInput = true,
                RedirectStandardOutput = true,
                RedirectStandardError = true,
                UseShellExecute = false,
                CreateNoWindow = true,
                StandardInputEncoding = new UTF8Encoding(false),
                StandardOutputEncoding = new UTF8Encoding(false),
            };
            psi.Environment["GAME_ROOT"] = childGameRoot;
            psi.Environment.Remove("TJA2FUMEN_DLL");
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
                        && J(r, "error").Contains("tja2fumen.dll", StringComparison.Ordinal);
                    Check("pre_scan returns file_hash for synthetic TJA", ok,
                        "no tja2fumen.dll reachable (GAME_ROOT=" + childGameRoot +
                        "); asserting missing-DLL error path. response: " + r);
                }
            }
            catch (Exception ex) { Check("pre_scan returns file_hash for synthetic TJA", false, ex.Message); }

            // Assertion 3: compute_hash succeeds without DLLs; other ops name missing tja2fumen.dll.
            var dllOps = new (string Name, string Req, bool Pure)[]
            {
                ("compute_hash", "{\"id\":10,\"op\":\"compute_hash\",\"path\":" + JsonSerializer.Serialize(tjaPath) + "}", true),
                ("convert_audio", "{\"id\":11,\"op\":\"convert_audio\",\"wave_path\":" +
                    JsonSerializer.Serialize(Path.Combine(tmpRoot, "x.wav")) +
                    ",\"cue_name\":\"SONG_X\",\"work_dir\":" + JsonSerializer.Serialize(tmpRoot) + "}", false),
                ("patch_acb_cue", "{\"id\":12,\"op\":\"patch_acb_cue\",\"acb_path\":" +
                    JsonSerializer.Serialize(Path.Combine(tmpRoot, "x.acb")) + ",\"cue_name\":\"SONG_X\"}", false),
                ("convert_song", "{\"id\":13,\"op\":\"convert_song\",\"items\":[{\"tja_path\":" +
                    JsonSerializer.Serialize(tjaPath) + ",\"wave_path\":" +
                    JsonSerializer.Serialize(Path.Combine(tmpRoot, "x.wav")) +
                    ",\"song_id\":\"tjatest\",\"song_file_name\":\"SONG_TJATEST\"}]}", false),
            };
            foreach (var (opName, req, isPure) in dllOps)
            {
                try
                {
                    var r = Parse(Send(req));
                    bool ok;
                    string detail;
                    if (isPure)
                    {
                        ok = r.TryGetProperty("ok", out var okEl) && okEl.GetBoolean()
                            && r.TryGetProperty("hash", out var h) && h.ValueKind == JsonValueKind.Number;
                        detail = "pure hash checked. response: " + r;
                    }
                    else if (dllsPresent)
                    {
                        ok = r.TryGetProperty("ok", out _);
                        detail = "tja2fumen bound; response shape checked. response: " + r;
                    }
                    else
                    {
                        ok = r.TryGetProperty("ok", out var okEl) && !okEl.GetBoolean()
                            && J(r, "error").Contains("tja2fumen.dll", StringComparison.Ordinal);
                        detail = "response: " + r;
                    }
                    Check("missing tja2fumen: " + opName, ok, detail);
                }
                catch (Exception ex)
                {
                    Check("missing tja2fumen: " + opName, false, ex.Message);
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
