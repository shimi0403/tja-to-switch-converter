// JSON-line protocol on stdin/stdout: one request object per line, one
// response object per line. Every response carries the request `id`;
// failures are {"id":n,"ok":false,"error":"..."}. `end` emits no
// response and exits 0; EOF also exits 0. Batch ops (pre_scan paths,
// convert_song items, compute_hash paths) run with Parallel.ForEach
// into preallocated slots, so items come back in request order.
//
// Diagnostics never go to stdout (that channel is the protocol);
// this file writes nothing except response lines.
using System.Collections;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;

namespace Bridge;

public static class BridgeProtocol
{
    private static readonly JsonSerializerOptions JsonOpts = new()
    {
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    private static readonly Regex TagRegex = new(
        @"</?(?:font|color|size|b|i|u|s|mark|mspace)(?:=[^>]*)?>",
        RegexOptions.IgnoreCase | RegexOptions.Compiled);

    private static readonly Dictionary<string, string> CourseMap =
        new(StringComparer.Ordinal)
        {
            { "Easy", "e" },
            { "Normal", "n" },
            { "Hard", "h" },
            { "Oni", "m" },
            { "Edit", "x" },
            { "Ura", "x" },
        };

    public static int Run(TextReader input, TextWriter output, GameBinder binder)
    {
        string line;
        while ((line = input.ReadLine()) != null)
        {
            if (string.IsNullOrWhiteSpace(line)) continue;
            string response = HandleLine(line, binder, out bool end);
            if (end)
            {
                output.Flush();
                return 0;
            }
            output.WriteLine(response);
            output.Flush();
        }
        return 0;
    }

    private static string HandleLine(string line, GameBinder binder, out bool end)
    {
        end = false;
        long id = 0;
        try
        {
            using var doc = JsonDocument.Parse(line);
            var req = doc.RootElement;
            if (req.ValueKind != JsonValueKind.Object)
                return Err(0, "request must be a JSON object");
            if (req.TryGetProperty("id", out var idEl) && idEl.ValueKind == JsonValueKind.Number)
                idEl.TryGetInt64(out id);
            if (!req.TryGetProperty("op", out var opEl) || opEl.ValueKind != JsonValueKind.String)
                return Err(id, "missing 'op'");
            string op = opEl.GetString();
            if (req.TryGetProperty("game_root", out var grEl)
                && grEl.ValueKind == JsonValueKind.String)
                binder.SetRequestRoot(grEl.GetString());

            switch (op)
            {
                case "end":
                    end = true;
                    return null;
                case "pre_scan": return HandlePreScan(req, id, binder);
                case "convert_song": return HandleConvertSong(req, id, binder);
                case "convert_audio": return HandleConvertAudio(req, id, binder);
                case "patch_acb_cue": return HandlePatchAcbCue(req, id, binder);
                case "compute_hash": return HandleComputeHash(req, id, binder);
                default: return Err(id, "unknown op: " + op);
            }
        }
        catch (BridgeBindException ex)
        {
            return Err(id, ex.Message);
        }
        catch (JsonException ex)
        {
            return Err(id, "invalid JSON: " + ex.Message);
        }
        catch (Exception ex)
        {
            return Err(id, GameBinder.Unwrap(ex).Message);
        }
    }

    // ---- pre_scan ----------------------------------------------------
    // Uses MurmurHash2.Hash(rawBytes) + tja2fumen Parsers.ParseTja and
    // Converters.ConvertTjaToFumen directly (replacing RF.TekaTeka's
    // TjaSongInfo.FromFile). `file_hash` is the raw uint32 number;
    // Rust formats it as tja{hash:x8}.
    private static string HandlePreScan(JsonElement req, long id, GameBinder binder)
    {
        var paths = GetStringArray(req, "paths");
        if (paths == null)
            return Err(id, "pre_scan requires a 'paths' array of strings");

        var ctx = binder.Converter;
        var items = new JsonObject[paths.Length];
        Parallel.ForEach(
            Enumerable.Range(0, paths.Length),
            new ParallelOptions { MaxDegreeOfParallelism = GetMaxParallel(req) },
            i =>
            {
                string path = paths[i];
                try
                {
                    byte[] rawBytes = File.ReadAllBytes(path);
                    uint fileHash = MurmurHash2.Hash(rawBytes);

                    object parsed = ctx.ParseTja.Invoke(null, new object[] { path });
                    if (parsed == null)
                        throw new InvalidOperationException("Parsers.ParseTja returned null.");

                    var courses = GameBinder.GetMemberValue(parsed, "courses") as IDictionary;
                    var stars = new int[5];
                    var shinuchi = new int[5];
                    var branches = new bool[5];
                    float songDelay = 0f;

                    for (int ci = 0; ci < Math.Min(5, ctx.CourseNames.Length); ci++)
                    {
                        string cn = ctx.CourseNames[ci];
                        if (courses == null || !courses.Contains(cn)) continue;
                        object tjaCourse = courses[cn];
                        if (tjaCourse == null) continue;

                        object fc = ctx.ConvertTjaToFumen.Invoke(null, new object[] { cn, tjaCourse, true });
                        if (fc != null)
                        {
                            shinuchi[ci] = Convert.ToInt32(GameBinder.GetMemberValue(fc, "shinuchiScore"));
                            if (GameBinder.GetMemberValue(fc, "measures") is IList measures && measures.Count > 0)
                            {
                                float bpm = Convert.ToSingle(GameBinder.GetMemberValue(measures[0], "bpm"));
                                if (float.IsFinite(bpm) && bpm > 0f)
                                {
                                    float delay = (60.0f / bpm) * 1000.0f * 4.0f;
                                    if (float.IsFinite(delay))
                                        songDelay = delay;
                                }
                            }
                        }
                        stars[ci] = Convert.ToInt32(GameBinder.GetMemberValue(tjaCourse, "level"));
                        branches[ci] = Convert.ToBoolean(GameBinder.GetMemberValue(tjaCourse, "hasBranches"));
                    }

                    object meta = GameBinder.GetMemberValue(parsed, "metadata");
                    string title = (string)GameBinder.GetMemberValue(meta, "title") ?? "";
                    string titleJa = (string)GameBinder.GetMemberValue(meta, "titleJA") ?? "";
                    string tDef = StripTags(!string.IsNullOrEmpty(titleJa) ? titleJa : title);
                    string tEn = StripTags((string)GameBinder.GetMemberValue(meta, "titleEN"));

                    string sub = (string)GameBinder.GetMemberValue(meta, "subtitle") ?? "";
                    string subJa = (string)GameBinder.GetMemberValue(meta, "subtitleJA") ?? "";
                    string sDef = StripTags(!string.IsNullOrEmpty(subJa) ? subJa : sub);
                    string sEn = StripTags((string)GameBinder.GetMemberValue(meta, "subtitleEN"));

                    string wave = (string)GameBinder.GetMemberValue(meta, "wave") ?? "";
                    double demoStart = Convert.ToDouble(GameBinder.GetMemberValue(meta, "demoStart"));
                    if (!double.IsFinite(demoStart)) demoStart = 0.0;

                    items[i] = new JsonObject
                    {
                        ["path"] = path,
                        ["file_hash"] = JsonValue.Create(fileHash),
                        ["title_ja"] = tDef,
                        ["title_en"] = Fallback(tEn, tDef),
                        ["title_tw"] = Fallback(StripTags((string)GameBinder.GetMemberValue(meta, "titleTW")), tDef),
                        ["title_cn"] = Fallback(StripTags((string)GameBinder.GetMemberValue(meta, "titleCN")), tDef),
                        ["title_ko"] = Fallback(StripTags((string)GameBinder.GetMemberValue(meta, "titleKO")), tDef),
                        ["subtitle_ja"] = sDef,
                        ["subtitle_en"] = Fallback(sEn, sDef),
                        ["subtitle_tw"] = Fallback(StripTags((string)GameBinder.GetMemberValue(meta, "subtitleTW")), sDef),
                        ["subtitle_cn"] = Fallback(StripTags((string)GameBinder.GetMemberValue(meta, "subtitleCN")), sDef),
                        ["subtitle_ko"] = Fallback(StripTags((string)GameBinder.GetMemberValue(meta, "subtitleKO")), sDef),
                        ["wave"] = wave,
                        ["song_delay"] = JsonValue.Create(float.IsFinite(songDelay) ? Convert.ToInt32(songDelay) : 0),
                        ["demo_start"] = JsonValue.Create(demoStart),
                        ["stars"] = ToJsonIntArray5(stars),
                        ["shinuchi_scores"] = ToJsonIntArray5(shinuchi),
                        ["branches"] = ToJsonBoolArray5(branches),
                    };
                }
                catch (Exception ex)
                {
                    items[i] = new JsonObject
                    {
                        ["path"] = path,
                        ["error"] = GameBinder.Unwrap(ex).Message,
                    };
                }
            });

        return Ok(id, new JsonObject { ["items"] = new JsonArray(items.Cast<JsonNode>().ToArray()) });
    }

    // ---- compute_hash (diagnostic only) ------------------------------
    // Built-in MurmurHash2.Hash(file bytes) (no external DLLs needed).
    private static string HandleComputeHash(JsonElement req, long id, GameBinder binder)
    {
        var paths = GetStringArray(req, "paths");
        if (paths != null)
        {
            var items = new JsonObject[paths.Length];
            Parallel.ForEach(
                Enumerable.Range(0, paths.Length),
                new ParallelOptions { MaxDegreeOfParallelism = GetMaxParallel(req) },
                i =>
                {
                    try
                    {
                        byte[] bytes = File.ReadAllBytes(paths[i]);
                        uint hash = MurmurHash2.Hash(bytes);
                        items[i] = new JsonObject
                        {
                            ["path"] = paths[i],
                            ["hash"] = JsonValue.Create(hash),
                        };
                    }
                    catch (Exception ex)
                    {
                        items[i] = new JsonObject
                        {
                            ["path"] = paths[i],
                            ["error"] = GameBinder.Unwrap(ex).Message,
                        };
                    }
                });
            return Ok(id, new JsonObject { ["items"] = new JsonArray(items.Cast<JsonNode>().ToArray()) });
        }

        string path = GetString(req, "path");
        if (string.IsNullOrEmpty(path))
            return Err(id, "compute_hash requires 'path' (string) or 'paths' (array)");
        byte[] data = File.ReadAllBytes(path);
        uint h = MurmurHash2.Hash(data);
        return Ok(id, new JsonObject { ["hash"] = JsonValue.Create(h) });
    }

    // ---- patch_acb_cue ------------------------------------------------
    private static string HandlePatchAcbCue(JsonElement req, long id, GameBinder binder)
    {
        string acbPath = GetString(req, "acb_path");
        string cueName = GetString(req, "cue_name");
        if (string.IsNullOrEmpty(acbPath) || string.IsNullOrEmpty(cueName))
            return Err(id, "patch_acb_cue requires 'acb_path' and 'cue_name'");
        byte[] bytes = GameBinder.UpdateAcbCueName(binder.Converter, acbPath, cueName);
        return BytesResponse(id, bytes, GetString(req, "output_path"));
    }

    // ---- convert_audio -------------------------------------------------
    private static string HandleConvertAudio(JsonElement req, long id, GameBinder binder)
    {
        string wavePath = GetString(req, "wave_path");
        string cueName = GetString(req, "cue_name");
        if (string.IsNullOrEmpty(wavePath) || string.IsNullOrEmpty(cueName))
            return Err(id, "convert_audio requires 'wave_path' and 'cue_name'");
        string workBase = GetString(req, "work_dir")
            ?? Path.Combine(Path.GetTempPath(), "bridge-audio-" + Guid.NewGuid().ToString("N"));
        string workDir = Path.Combine(workBase, "audio-" + Guid.NewGuid().ToString("N"));
        try
        {
            byte[] bytes = GameBinder.ConvertAudioToAcbBytes(
                binder.Converter, wavePath, cueName,
                GetBool(req, "is_preview", false),
                GetInt(req, "offset_ms", 0),
                workDir);
            return BytesResponse(id, bytes, GetString(req, "output_path"));
        }
        finally
        {
            TryDeleteDir(workDir);
        }
    }

    // ---- convert_song --------------------------------------------------
    // Faithful port of the per-song body of ParallelSongConverter.ConvertAll
    // (UnityFsHelper.cs), minus bundle writing and genre exclusion: those
    // are Rust-side concerns (unityfs writer, converter-core rules). The
    // bridge returns fumen bytes (one copy per difficulty suffix), the
    // practice CSV bytes (with UTF-8 BOM, as ConvertAll writes them), and
    // the song/preview ACB bytes, base64-encoded. 2P duplication is a
    // bundle-layout step in Rust, so there is nothing to do for it here.
    private static string HandleConvertSong(JsonElement req, long id, GameBinder binder)
    {
        if (!req.TryGetProperty("items", out var itemsEl) || itemsEl.ValueKind != JsonValueKind.Array)
            return Err(id, "convert_song requires an 'items' array");

        var ctx = binder.Converter;
        var itemList = itemsEl.EnumerateArray().ToList();
        string requestWorkBase = GetString(req, "work_dir")
            ?? Path.Combine(Path.GetTempPath(), "bridge-convert-" + Guid.NewGuid().ToString("N"));
        bool generatedBase = !req.TryGetProperty("work_dir", out _);

        var results = new JsonObject[itemList.Count];
        Parallel.ForEach(
            Enumerable.Range(0, itemList.Count),
            new ParallelOptions { MaxDegreeOfParallelism = GetMaxParallel(req) },
            i => { results[i] = ConvertOneSong(ctx, itemList[i], requestWorkBase); });

        if (generatedBase) TryDeleteDir(requestWorkBase);
        return Ok(id, new JsonObject { ["items"] = new JsonArray(results.Cast<JsonNode>().ToArray()) });
    }

    private static JsonObject ConvertOneSong(ConverterReflectContext ctx, JsonElement item, string workBase)
    {
        string tjaPath = GetString(item, "tja_path");
        string wavePath = GetString(item, "wave_path");
        string songId = GetString(item, "song_id") ?? "";
        string songFileName = GetString(item, "song_file_name");
        string previewFileName = GetString(item, "preview_file_name")
            ?? (string.IsNullOrEmpty(songFileName) ? null : "P" + songFileName);
        int songDelay = GetInt(item, "song_delay", 0);
        double demoStart = GetDouble(item, "demo_start", 0.0);
        bool skipPreview = GetBool(item, "skip_preview_audio", false);
        bool skipCsv = GetBool(item, "skip_practice_csv", false);
        string itemWorkBase = GetString(item, "work_dir") ?? workBase;
        string songWorkDir = Path.Combine(itemWorkBase,
            string.IsNullOrEmpty(songId) ? "song" : Path.GetFileName(songId));

        JsonObject Fail(string message, bool excluded)
        {
            var o = new JsonObject
            {
                ["song_id"] = songId,
                ["ok"] = false,
                ["excluded"] = excluded,
                ["error_message"] = message,
            };
            return o;
        }

        try
        {
            if (string.IsNullOrEmpty(tjaPath) || string.IsNullOrEmpty(wavePath)
                || string.IsNullOrEmpty(songId) || string.IsNullOrEmpty(songFileName))
                return Fail("convert_song item requires 'tja_path', 'wave_path', 'song_id', 'song_file_name'", false);

            string baseName = Path.GetFileNameWithoutExtension(tjaPath) ?? "";
            object parsed = ctx.ParseTja.Invoke(null, new object[] { tjaPath });
            var courses = (IDictionary)GameBinder.GetMemberValue(parsed, "courses");
            if (courses == null || courses.Count == 0)
                return Fail("Skipping '" + baseName + "' (no valid courses)", true);

            // Genre/exclusion (IsExcluded/ResolveGenreNo in UnityFsHelper)
            // deliberately not applied here; Rust decides inclusion.
            var fumenBytesMap = new Dictionary<string, byte[]>(StringComparer.Ordinal);
            var fcList = (IList)Activator.CreateInstance(
                typeof(List<>).MakeGenericType(ctx.FumenCourseType));

            foreach (DictionaryEntry de in courses)
            {
                string ck = (string)de.Key;
                if (!CourseMap.TryGetValue(ck, out string suffix)) continue;
                object fc = ctx.ConvertTjaToFumen.Invoke(null, new object[] { ck, de.Value, true });
                ctx.FixDkNoteTypesCourse.Invoke(null, new object[] { fc });
                fcList.Add(fc);
                fumenBytesMap[suffix] = (byte[])ctx.GetFumenBytes.Invoke(null, new object[] { fc });
            }

            bool anySupported = false;
            foreach (string pref in new[] { "m", "h", "n", "e", "x" })
                if (fumenBytesMap.ContainsKey(pref)) { anySupported = true; break; }
            if (!anySupported)
                return Fail("Skipping '" + baseName + "' (no supported difficulty)", true);

            var result = new JsonObject
            {
                ["song_id"] = songId,
                ["ok"] = true,
                ["excluded"] = false,
            };

            var fumenObj = new JsonObject();
            foreach (var kv in fumenBytesMap)
                fumenObj[kv.Key] = Convert.ToBase64String(kv.Value);
            result["fumen"] = fumenObj;

            if (!skipCsv)
            {
                string csvText = (string)ctx.GenerateCsv.Invoke(
                    null, new object[] { fcList, songId, wavePath });
                var utf8Bom = new UTF8Encoding(true);
                byte[] preamble = utf8Bom.GetPreamble();
                byte[] csvBody = utf8Bom.GetBytes(csvText ?? "");
                byte[] csvBytes = new byte[preamble.Length + csvBody.Length];
                Buffer.BlockCopy(preamble, 0, csvBytes, 0, preamble.Length);
                Buffer.BlockCopy(csvBody, 0, csvBytes, preamble.Length, csvBody.Length);
                result["csv_base64"] = Convert.ToBase64String(csvBytes);
            }

            string songDir = Path.GetDirectoryName(tjaPath) ?? "";
            string waveBase = Path.GetFileNameWithoutExtension(wavePath);
            string localAcb = Path.Combine(songDir, waveBase + ".acb");
            byte[] acbBytes = File.Exists(localAcb)
                ? GameBinder.UpdateAcbCueName(ctx, localAcb, songFileName)
                : GameBinder.ConvertAudioToAcbBytes(ctx, wavePath, songFileName, false, songDelay, songWorkDir);
            result["acb_base64"] = Convert.ToBase64String(acbBytes);

            if (!skipPreview)
            {
                string localPreviewAcb = Path.Combine(songDir, "P" + waveBase + ".acb");
                byte[] previewBytes = File.Exists(localPreviewAcb)
                    ? GameBinder.UpdateAcbCueName(ctx, localPreviewAcb, previewFileName)
                    : GameBinder.ConvertAudioToAcbBytes(
                        ctx, wavePath, previewFileName, true, (int)(demoStart * 1000.0), songWorkDir);
                result["preview_acb_base64"] = Convert.ToBase64String(previewBytes);
            }

            return result;
        }
        catch (Exception ex)
        {
            var inner = GameBinder.Unwrap(ex);
            return Fail("Failed to convert '" + tjaPath + "': " + inner.Message, false);
        }
        finally
        {
            TryDeleteDir(songWorkDir);
        }
    }

    // ---- helpers -------------------------------------------------------

    private static string BytesResponse(long id, byte[] bytes, string outputPath)
    {
        if (!string.IsNullOrEmpty(outputPath))
        {
            string dir = Path.GetDirectoryName(outputPath);
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
            File.WriteAllBytes(outputPath, bytes);
            return Ok(id, new JsonObject
            {
                ["output_path"] = outputPath,
                ["size"] = JsonValue.Create(bytes.LongLength),
            });
        }
        return Ok(id, new JsonObject
        {
            ["acb_base64"] = Convert.ToBase64String(bytes),
            ["size"] = JsonValue.Create(bytes.LongLength),
        });
    }

    internal static string Ok(long id, JsonObject payload)
    {
        var o = new JsonObject { ["id"] = id, ["ok"] = true };
        // DeepClone: payload child nodes already have a parent (the
        // payload); assigning them directly throws "The node already
        // has a parent" and would fail every success response.
        foreach (var kv in payload) o[kv.Key] = kv.Value?.DeepClone();
        return o.ToJsonString(JsonOpts);
    }

    private static string Err(long id, string error) =>
        new JsonObject { ["id"] = id, ["ok"] = false, ["error"] = error }.ToJsonString(JsonOpts);

    private static int GetMaxParallel(JsonElement req)
    {
        int v = GetInt(req, "max_parallel", 0);
        if (v <= 0) v = Math.Max(1, Math.Min(Environment.ProcessorCount, 12));
        return Math.Max(1, v);
    }

    private static string GetString(JsonElement req, string name) =>
        req.ValueKind == JsonValueKind.Object
        && req.TryGetProperty(name, out var v)
        && v.ValueKind == JsonValueKind.String
            ? v.GetString() : null;

    private static bool GetBool(JsonElement req, string name, bool fallback) =>
        req.ValueKind == JsonValueKind.Object
        && req.TryGetProperty(name, out var v)
        && (v.ValueKind == JsonValueKind.True || v.ValueKind == JsonValueKind.False)
            ? v.GetBoolean() : fallback;

    private static int GetInt(JsonElement req, string name, int fallback) =>
        req.ValueKind == JsonValueKind.Object
        && req.TryGetProperty(name, out var v)
        && v.ValueKind == JsonValueKind.Number
        && v.TryGetInt32(out int n)
            ? n : fallback;

    private static double GetDouble(JsonElement req, string name, double fallback) =>
        req.ValueKind == JsonValueKind.Object
        && req.TryGetProperty(name, out var v)
        && v.ValueKind == JsonValueKind.Number
        && v.TryGetDouble(out double n)
            ? n : fallback;

    private static string[] GetStringArray(JsonElement req, string name)
    {
        if (req.ValueKind != JsonValueKind.Object
            || !req.TryGetProperty(name, out var v)
            || v.ValueKind != JsonValueKind.Array)
            return null;
        var list = new List<string>();
        foreach (var el in v.EnumerateArray())
        {
            if (el.ValueKind != JsonValueKind.String) return null;
            list.Add(el.GetString());
        }
        return list.ToArray();
    }

    private static void TryDeleteDir(string dir)
    {
        try { if (!string.IsNullOrEmpty(dir) && Directory.Exists(dir)) Directory.Delete(dir, true); }
        catch { }
    }

    private static string StripTags(string text) =>
        string.IsNullOrEmpty(text) ? "" : TagRegex.Replace(text, "").Trim();

    private static string Fallback(string value, string fallback) =>
        string.IsNullOrEmpty(value) ? fallback : value;

    private static JsonArray ToJsonIntArray5(object val)
    {
        var arr = new JsonArray();
        if (val is IList list)
        {
            int n = Math.Min(5, list.Count);
            for (int i = 0; i < n; i++) arr.Add(JsonValue.Create(Convert.ToInt32(list[i])));
        }
        while (arr.Count < 5) arr.Add(JsonValue.Create(0));
        return arr;
    }

    private static JsonArray ToJsonBoolArray5(object val)
    {
        var arr = new JsonArray();
        if (val is IList list)
        {
            int n = Math.Min(5, list.Count);
            for (int i = 0; i < n; i++) arr.Add(JsonValue.Create(Convert.ToBoolean(list[i])));
        }
        while (arr.Count < 5) arr.Add(JsonValue.Create(false));
        return arr;
    }
}
