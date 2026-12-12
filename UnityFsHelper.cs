using System;
using System.Collections;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;

namespace TaikoSwitch
{
    public class BundleAsset
    {
        public string ContainerKey { get; set; }
        public string AssetName { get; set; }
        public byte[] Data { get; set; }
        public long PathId { get; set; }
    }

    public class BundleData
    {
        public string UnityVersion { get; set; }
        public int TargetPlatform { get; set; }
        public Dictionary<int, byte[]> TypeBlobs { get; set; }
        public List<BundleAsset> Assets { get; set; }
    }

    public static class UnityFsHelper
    {
        private const int ChunkSize = 131072; // 128 KB
        [ThreadStatic]
        private static int[] _lz4HashTable;
        [ThreadStatic]
        private static byte[] _lz4ProbeBuf;

        public static byte[] Lz4Decompress(byte[] src, int uncompressedSize)
        {
            byte[] dst = new byte[uncompressedSize];
            int ip = 0;
            int op = 0;
            int n = src.Length;

            while (ip < n)
            {
                int token = src[ip++];
                int litLen = token >> 4;
                if (litLen == 15)
                {
                    int b;
                    do
                    {
                        b = src[ip++];
                        litLen += b;
                    } while (b == 255);
                }

                if (litLen > 0)
                {
                    Buffer.BlockCopy(src, ip, dst, op, litLen);
                    ip += litLen;
                    op += litLen;
                }

                if (ip >= n) break;

                int offset = src[ip] | (src[ip + 1] << 8);
                ip += 2;
                if (offset <= 0 || offset > op)
                    throw new InvalidDataException("Invalid LZ4 match offset: " + offset);

                int matchLen = (token & 0x0F) + 4;
                if ((token & 0x0F) == 15)
                {
                    int b;
                    do
                    {
                        b = src[ip++];
                        matchLen += b;
                    } while (b == 255);
                }

                int mPos = op - offset;
                for (int k = 0; k < matchLen; k++)
                {
                    dst[op++] = dst[mPos + k];
                }
            }

            if (op != uncompressedSize)
            {
                byte[] trimmed = new byte[op];
                Buffer.BlockCopy(dst, 0, trimmed, 0, op);
                return trimmed;
            }
            return dst;
        }

        public static byte[] Lz4Compress(byte[] src)
        {
            int srcLen = src.Length;
            if (srcLen == 0) return new byte[0];

            // Small inputs cannot be meaningfully compressed in LZ4 due to MFLIMIT=12
            if (srcLen < 16)
            {
                return EncodeLiteralsOnly(src, 0, srcLen);
            }

            int[] hashTable = _lz4HashTable;
            if (hashTable == null)
            {
                hashTable = new int[65536];
                _lz4HashTable = hashTable;
            }
            for (int i = 0; i < hashTable.Length; i++) hashTable[i] = -1;

            // Worst case LZ4 block size is slightly larger than srcLen
            byte[] dst = new byte[srcLen + (srcLen / 255) + 32];
            int ip = 0;
            int anchor = 0;
            int op = 0;
            int mflimit = srcLen - 12;
            int lastLiteralsLimit = srcLen - 5;

            while (ip <= mflimit)
            {
                uint seq = ReadU32LE(src, ip);
                int h = (int)(((seq * 2654435761u) >> 16) & 0xFFFF);
                int refIdx = hashTable[h];
                hashTable[h] = ip;

                int offset = ip - refIdx;
                if (refIdx < 0 || offset <= 0 || offset > 65535 || ReadU32LE(src, refIdx) != seq)
                {
                    ip++;
                    continue;
                }

                // Extend match backward if possible within anchor? (Skip to keep simple and safe)
                // Extend match forward up to lastLiteralsLimit
                int matchStart = refIdx + 4;
                int cur = ip + 4;
                while (cur < lastLiteralsLimit && src[cur] == src[matchStart])
                {
                    cur++;
                    matchStart++;
                }
                int matchLen = cur - ip; // >= 4

                int litLen = ip - anchor;
                int tokenPos = op++;
                int token = (litLen >= 15 ? 15 : litLen) << 4;
                int mlCode = matchLen - 4;
                token |= (mlCode >= 15 ? 15 : mlCode);
                dst[tokenPos] = (byte)token;

                if (litLen >= 15)
                {
                    int rem = litLen - 15;
                    while (rem >= 255)
                    {
                        dst[op++] = 255;
                        rem -= 255;
                    }
                    dst[op++] = (byte)rem;
                }

                if (litLen > 0)
                {
                    Buffer.BlockCopy(src, anchor, dst, op, litLen);
                    op += litLen;
                }

                // Match offset (little-endian uint16)
                dst[op++] = (byte)(offset & 0xFF);
                dst[op++] = (byte)((offset >> 8) & 0xFF);

                if (mlCode >= 15)
                {
                    int rem = mlCode - 15;
                    while (rem >= 255)
                    {
                        dst[op++] = 255;
                        rem -= 255;
                    }
                    dst[op++] = (byte)rem;
                }

                ip = cur;
                anchor = ip;
            }

            // Emit remaining literals
            int lastLit = srcLen - anchor;
            int lastToken = (lastLit >= 15 ? 15 : lastLit) << 4;
            dst[op++] = (byte)lastToken;
            if (lastLit >= 15)
            {
                int rem = lastLit - 15;
                while (rem >= 255)
                {
                    dst[op++] = 255;
                    rem -= 255;
                }
                dst[op++] = (byte)rem;
            }
            if (lastLit > 0)
            {
                Buffer.BlockCopy(src, anchor, dst, op, lastLit);
                op += lastLit;
            }

            byte[] result = new byte[op];
            Buffer.BlockCopy(dst, 0, result, 0, op);
            return result;
        }

        private static byte[] EncodeLiteralsOnly(byte[] src, int offset, int len)
        {
            using (var ms = new MemoryStream())
            {
                int token = (len >= 15 ? 15 : len) << 4;
                ms.WriteByte((byte)token);
                if (len >= 15)
                {
                    int rem = len - 15;
                    while (rem >= 255)
                    {
                        ms.WriteByte(255);
                        rem -= 255;
                    }
                    ms.WriteByte((byte)rem);
                }
                if (len > 0) ms.Write(src, offset, len);
                return ms.ToArray();
            }
        }

        private static uint ReadU32LE(byte[] b, int i)
        {
            return (uint)(b[i] | (b[i + 1] << 8) | (b[i + 2] << 16) | (b[i + 3] << 24));
        }

        public static BundleData ReadBundle(string path)
        {
            byte[] data = File.ReadAllBytes(path);
            int pos = 0;
            string sig = ReadCStr(data, ref pos);
            if (sig != "UnityFS")
                throw new InvalidDataException("Not a UnityFS bundle: " + path);

            uint ver = ReadU32BE(data, ref pos);
            string verPlayer = ReadCStr(data, ref pos);
            string verEngine = ReadCStr(data, ref pos);
            ulong size = ReadU64BE(data, ref pos);
            uint cInfoSz = ReadU32BE(data, ref pos);
            uint uInfoSz = ReadU32BE(data, ref pos);
            uint flags = ReadU32BE(data, ref pos);

            if (ver >= 7)
                pos = (pos + 15) & ~15;

            int compType = (int)(flags & 0x3F);
            bool atEnd = (flags & 0x80) != 0;

            byte[] infoRaw = new byte[cInfoSz];
            int blocksStart;
            if (atEnd)
            {
                Buffer.BlockCopy(data, data.Length - (int)cInfoSz, infoRaw, 0, (int)cInfoSz);
                blocksStart = pos;
            }
            else
            {
                Buffer.BlockCopy(data, pos, infoRaw, 0, (int)cInfoSz);
                blocksStart = pos + (int)cInfoSz;
            }

            if ((flags & 0x200) != 0)
                blocksStart = (blocksStart + 15) & ~15;

            byte[] info;
            if (compType == 0) info = infoRaw;
            else if (compType == 2 || compType == 3) info = Lz4Decompress(infoRaw, (int)uInfoSz);
            else throw new NotSupportedException("Unsupported UnityFS info compression: " + compType);

            int ip = 16; // skip 16-byte hash
            int blockCount = (int)ReadU32BE(info, ref ip);
            var blocks = new List<(uint uSz, uint cSz, ushort bFlags)>(blockCount);
            long totalUncompressed = 0;
            for (int i = 0; i < blockCount; i++)
            {
                uint uSz = ReadU32BE(info, ref ip);
                uint cSz = ReadU32BE(info, ref ip);
                ushort bFlags = ReadU16BE(info, ref ip);
                blocks.Add((uSz, cSz, bFlags));
                totalUncompressed += uSz;
            }

            int nodeCount = (int)ReadU32BE(info, ref ip);
            if (nodeCount == 0) throw new InvalidDataException("UnityFS has no directory nodes.");

            ulong nodeOff = ReadU64BE(info, ref ip);
            ulong nodeSz = ReadU64BE(info, ref ip);
            uint nodeFlags = ReadU32BE(info, ref ip);
            string nodePath = ReadCStr(info, ref ip);

            byte[] raw = new byte[totalUncompressed];
            int bp = blocksStart;
            int rp = 0;
            foreach (var blk in blocks)
            {
                int bc = blk.bFlags & 0x3F;
                byte[] chunk = new byte[blk.cSz];
                Buffer.BlockCopy(data, bp, chunk, 0, (int)blk.cSz);
                bp += (int)blk.cSz;

                if (bc == 0)
                {
                    Buffer.BlockCopy(chunk, 0, raw, rp, (int)blk.cSz);
                    rp += (int)blk.cSz;
                }
                else if (bc == 2 || bc == 3)
                {
                    byte[] dec = Lz4Decompress(chunk, (int)blk.uSz);
                    Buffer.BlockCopy(dec, 0, raw, rp, dec.Length);
                    rp += dec.Length;
                }
                else
                {
                    throw new NotSupportedException("Unsupported UnityFS block compression: " + bc);
                }
            }

            byte[] sf = new byte[nodeSz];
            Buffer.BlockCopy(raw, (int)nodeOff, sf, 0, (int)nodeSz);
            return ParseSerializedFile(sf);
        }

        public static string ExtractFirstTextAssetUtf8(string path)
        {
            var bd = ReadBundle(path);
            if (bd.Assets.Count == 0)
                throw new InvalidDataException("No TextAsset found in: " + path);
            byte[] bytes = bd.Assets[0].Data;
            int start = 0;
            if (bytes.Length >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF)
                start = 3;
            return Encoding.UTF8.GetString(bytes, start, bytes.Length - start);
        }

        private static BundleData ParseSerializedFile(byte[] sf)
        {
            int pos = 0;
            uint mMeta = ReadU32BE(sf, ref pos);
            uint mFile = ReadU32BE(sf, ref pos);
            uint mVer = ReadU32BE(sf, ref pos);
            uint mDataOff = ReadU32BE(sf, ref pos);
            byte endian = sf[pos];
            pos += 4; // endian + 3 reserved

            ulong dataOffset;
            if (mVer >= 22)
            {
                uint meta22 = ReadU32BE(sf, ref pos);
                ulong file22 = ReadU64BE(sf, ref pos);
                dataOffset = ReadU64BE(sf, ref pos);
                ulong unk = ReadU64BE(sf, ref pos);
            }
            else
            {
                dataOffset = mDataOff;
            }

            if (endian != 0)
                throw new NotSupportedException("Big-endian SerializedFile is not supported.");

            string unityVer = ReadCStr(sf, ref pos);
            int targetPlat = ReadI32LE(sf, ref pos);
            byte enableTT = sf[pos++];
            int typeCount = ReadI32LE(sf, ref pos);

            var typeBlobs = new Dictionary<int, byte[]>();
            var types = new List<int>(typeCount);
            for (int i = 0; i < typeCount; i++)
            {
                int tStart = pos;
                int cid = ReadI32LE(sf, ref pos);
                byte isStripped = sf[pos++];
                short scriptIdx = (short)ReadI16LE(sf, ref pos);
                if (cid == 114) pos += 16; // m_ScriptID
                pos += 16; // m_OldTypeHash
                if (enableTT != 0)
                {
                    int nNodes = ReadI32LE(sf, ref pos);
                    int strBufSz = ReadI32LE(sf, ref pos);
                    int nodeSz = (mVer >= 19) ? 32 : 24;
                    pos += nNodes * nodeSz + strBufSz;
                    if (mVer >= 21)
                    {
                        int depCnt = ReadI32LE(sf, ref pos);
                        pos += depCnt * 4;
                    }
                }
                int tLen = pos - tStart;
                byte[] tBlob = new byte[tLen];
                Buffer.BlockCopy(sf, tStart, tBlob, 0, tLen);
                typeBlobs[cid] = tBlob;
                types.Add(cid);
            }

            int objCount = ReadI32LE(sf, ref pos);
            var textAssets = new Dictionary<long, BundleAsset>();
            var containerByPathId = new Dictionary<long, string>();
            var orderList = new List<long>();

            for (int i = 0; i < objCount; i++)
            {
                pos = (pos + 3) & ~3;
                long pathId;
                ulong byteStart;
                int byteSize;
                int typeIdx;
                if (mVer >= 22)
                {
                    pathId = ReadI64LE(sf, ref pos);
                    byteStart = ReadU64LE(sf, ref pos);
                    byteSize = ReadI32LE(sf, ref pos);
                    typeIdx = ReadI32LE(sf, ref pos);
                }
                else
                {
                    pathId = ReadI64LE(sf, ref pos);
                    byteStart = ReadU32LE(sf, ref pos);
                    byteSize = ReadI32LE(sf, ref pos);
                    typeIdx = ReadI32LE(sf, ref pos);
                }

                int cid = types[typeIdx];
                int absOff = (int)((long)dataOffset + (long)byteStart);
                if (cid == 49)
                {
                    int p = absOff;
                    int nlen = ReadI32LE(sf, ref p);
                    string name = Encoding.UTF8.GetString(sf, p, nlen);
                    p += (nlen + 3) & ~3;
                    int dlen = ReadI32LE(sf, ref p);
                    byte[] content = new byte[dlen];
                    Buffer.BlockCopy(sf, p, content, 0, dlen);
                    textAssets[pathId] = new BundleAsset
                    {
                        PathId = pathId,
                        AssetName = name,
                        Data = content
                    };
                    orderList.Add(pathId);
                }
                else if (cid == 142)
                {
                    int p = absOff;
                    int nlen = ReadI32LE(sf, ref p);
                    p += (nlen + 3) & ~3;
                    int preCnt = ReadI32LE(sf, ref p);
                    p += preCnt * 12;
                    int contCnt = ReadI32LE(sf, ref p);
                    for (int c = 0; c < contCnt; c++)
                    {
                        int klen = ReadI32LE(sf, ref p);
                        string key = Encoding.UTF8.GetString(sf, p, klen);
                        p += (klen + 3) & ~3;
                        p += 12; // preloadIndex, preloadSize, fileID
                        long targetPid = ReadI64LE(sf, ref p);
                        containerByPathId[targetPid] = key;
                    }
                }
            }

            var assets = new List<BundleAsset>(orderList.Count);
            foreach (long pid in orderList)
            {
                var a = textAssets[pid];
                string ck;
                if (containerByPathId.TryGetValue(pid, out ck))
                    a.ContainerKey = ck;
                assets.Add(a);
            }

            return new BundleData
            {
                UnityVersion = unityVer,
                TargetPlatform = targetPlat,
                TypeBlobs = typeBlobs,
                Assets = assets
            };
        }

        public static void WriteBundle(string outPath, string bundleName, IList<BundleAsset> assets, byte[] typeBlob49, byte[] typeBlob142)
        {
            if (assets == null) throw new ArgumentNullException("assets");
            if (typeBlob49 == null || typeBlob142 == null)
                throw new ArgumentNullException("TypeBlobs must not be null.");

            var sortedAssets = assets
                .OrderBy(a => a.ContainerKey ?? string.Empty, StringComparer.Ordinal)
                .ToList();

            byte[] sf = BuildSerializedFile(bundleName, sortedAssets, typeBlob49, typeBlob142);

            string cabName;
            using (var md5 = MD5.Create())
            {
                byte[] h = md5.ComputeHash(Encoding.UTF8.GetBytes(bundleName));
                var sb = new StringBuilder(36);
                sb.Append("CAB-");
                foreach (byte b in h) sb.Append(b.ToString("x2"));
                cabName = sb.ToString();
            }

            // Compress SerializedFile in 128 KB blocks (skip full LZ4 pass for incompressible HCA audio blocks)
            var blockDatas = new List<byte[]>();
            var blockMeta = new List<(uint uSz, uint cSz, ushort bFlags)>();
            for (int off = 0; off < sf.Length; off += ChunkSize)
            {
                int uSz = Math.Min(ChunkSize, sf.Length - off);
                byte[] slice = new byte[uSz];
                Buffer.BlockCopy(sf, off, slice, 0, uSz);
                bool tryFull = true;
                if (uSz >= 4096)
                {
                    byte[] probe = _lz4ProbeBuf;
                    if (probe == null)
                    {
                        probe = new byte[4096];
                        _lz4ProbeBuf = probe;
                    }
                    Buffer.BlockCopy(slice, 0, probe, 0, 4096);
                    if (Lz4Compress(probe).Length >= 4064)
                        tryFull = false;
                }
                byte[] comp = tryFull ? Lz4Compress(slice) : null;
                if (comp != null && comp.Length < uSz)
                {
                    blockDatas.Add(comp);
                    blockMeta.Add(((uint)uSz, (uint)comp.Length, (ushort)2));
                }
                else
                {
                    blockDatas.Add(slice);
                    blockMeta.Add(((uint)uSz, (uint)uSz, (ushort)0));
                }
            }

            byte[] uInfoBytes;
            using (var ms = new MemoryStream())
            {
                ms.Write(new byte[16], 0, 16); // uncompressedDataHash (16B zeros)
                WriteU32BE(ms, (uint)blockMeta.Count);
                foreach (var bm in blockMeta)
                {
                    WriteU32BE(ms, bm.uSz);
                    WriteU32BE(ms, bm.cSz);
                    WriteU16BE(ms, bm.bFlags);
                }
                WriteU32BE(ms, 1); // nodeCount = 1
                WriteU64BE(ms, 0); // offset
                WriteU64BE(ms, (ulong)sf.Length); // size
                WriteU32BE(ms, 4); // node flags (serialized file)
                WriteCStr(ms, cabName);
                uInfoBytes = ms.ToArray();
            }

            byte[] cInfoComp = Lz4Compress(uInfoBytes);
            byte[] cInfoBytes;
            uint archiveFlags;
            if (cInfoComp.Length < uInfoBytes.Length)
            {
                cInfoBytes = cInfoComp;
                archiveFlags = 0xC2; // blocksInfo at end + blocksAndDirectoryInfoCombined + LZ4
            }
            else
            {
                cInfoBytes = uInfoBytes;
                archiveFlags = 0xC0; // blocksInfo at end + blocksAndDirectoryInfoCombined + None
            }

            // Calculate header length + 16B alignment
            int headerBaseLen =
                Encoding.ASCII.GetByteCount("UnityFS") + 1 +
                4 + // ver = 7
                Encoding.ASCII.GetByteCount("5.x.x") + 1 +
                Encoding.ASCII.GetByteCount("2020.3.26f1") + 1 +
                8 + 4 + 4 + 4;
            int alignedHeaderLen = (headerBaseLen + 15) & ~15;

            long blocksTotalLen = 0;
            foreach (var bd in blockDatas) blocksTotalLen += bd.Length;
            ulong totalSize = (ulong)(alignedHeaderLen + blocksTotalLen + cInfoBytes.Length);

            string dir = Path.GetDirectoryName(outPath);
            if (!string.IsNullOrEmpty(dir) && !Directory.Exists(dir))
                Directory.CreateDirectory(dir);

            using (var fs = new FileStream(outPath, FileMode.Create, FileAccess.Write, FileShare.None))
            {
                WriteCStr(fs, "UnityFS");
                WriteU32BE(fs, 7);
                WriteCStr(fs, "5.x.x");
                WriteCStr(fs, "2020.3.26f1");
                WriteU64BE(fs, totalSize);
                WriteU32BE(fs, (uint)cInfoBytes.Length);
                WriteU32BE(fs, (uint)uInfoBytes.Length);
                WriteU32BE(fs, archiveFlags);

                int pad = alignedHeaderLen - headerBaseLen;
                for (int i = 0; i < pad; i++) fs.WriteByte(0);

                foreach (var bd in blockDatas)
                    fs.Write(bd, 0, bd.Length);

                fs.Write(cInfoBytes, 0, cInfoBytes.Length);
            }
        }

        private static byte[] BuildSerializedFile(string bundleName, IList<BundleAsset> assets, byte[] typeBlob49, byte[] typeBlob142)
        {
            // 1. Serialize objects data first so we know exact offsets and sizes
            // PathId 1 = AssetBundle (typeIndex 0), PathId 2..N+1 = TextAssets (typeIndex 1)
            byte[] abBlob = BuildAssetBundleObject(bundleName, assets);
            var textBlobs = new List<byte[]>(assets.Count);
            foreach (var a in assets)
                textBlobs.Add(BuildTextAssetObject(a.AssetName, a.Data));

            var dataMs = new MemoryStream();
            var objRecords = new List<(long pathId, ulong byteStart, int byteSize, int typeIdx)>(1 + assets.Count);

            // Object 0: AssetBundle (PathId = 1)
            objRecords.Add((1L, 0UL, abBlob.Length, 0));
            dataMs.Write(abBlob, 0, abBlob.Length);

            // Objects 1..N: TextAssets
            for (int i = 0; i < assets.Count; i++)
            {
                AlignStream(dataMs, 8);
                ulong start = (ulong)dataMs.Position;
                byte[] tb = textBlobs[i];
                objRecords.Add((2L + i, start, tb.Length, 1));
                dataMs.Write(tb, 0, tb.Length);
            }

            byte[] dataSection = dataMs.ToArray();

            // 2. Build metadata section (starts right after 48-byte header)
            byte[] metaSection;
            using (var ms = new MemoryStream())
            {
                WriteCStr(ms, "2020.3.26f1");
                WriteI32LE(ms, 38); // BuildTarget.Switch
                ms.WriteByte(1);    // enableTypeTree
                WriteI32LE(ms, 2);  // typeCount = 2 ([142, 49])
                ms.Write(typeBlob142, 0, typeBlob142.Length);
                ms.Write(typeBlob49, 0, typeBlob49.Length);

                WriteI32LE(ms, objRecords.Count);
                foreach (var rec in objRecords)
                {
                    // Align relative to file start: 48 is divisible by 4, so local position alignment by 4 matches
                    AlignStream(ms, 4);
                    WriteI64LE(ms, rec.pathId);
                    WriteU64LE(ms, rec.byteStart);
                    WriteI32LE(ms, rec.byteSize);
                    WriteI32LE(ms, rec.typeIdx);
                }

                WriteI32LE(ms, 0); // scriptTypes count
                WriteI32LE(ms, 0); // externals count
                WriteI32LE(ms, 0); // refTypes count
                ms.WriteByte(0);   // userInformation ""

                metaSection = ms.ToArray();
            }

            uint metaSize = (uint)metaSection.Length;
            ulong dataOffset = (ulong)Math.Max(4096, ((48 + metaSection.Length) + 15) & ~15);
            ulong fileSize = dataOffset + (ulong)dataSection.Length;

            byte[] result = new byte[fileSize];
            using (var outMs = new MemoryStream(result))
            {
                // 48-byte SerializedFile v22 header (big-endian fields)
                WriteU32BE(outMs, 0);
                WriteU32BE(outMs, 0);
                WriteU32BE(outMs, 22);
                WriteU32BE(outMs, 0);
                outMs.WriteByte(0); // little-endian body
                outMs.WriteByte(0);
                outMs.WriteByte(0);
                outMs.WriteByte(0);
                WriteU32BE(outMs, metaSize);
                WriteU64BE(outMs, fileSize);
                WriteU64BE(outMs, dataOffset);
                WriteU64BE(outMs, 0);

                outMs.Write(metaSection, 0, metaSection.Length);
                outMs.Position = (long)dataOffset;
                outMs.Write(dataSection, 0, dataSection.Length);
            }
            return result;
        }

        private static byte[] BuildAssetBundleObject(string bundleName, IList<BundleAsset> assets)
        {
            using (var ms = new MemoryStream())
            {
                WriteAlignedString(ms, bundleName);

                // m_PreloadTable
                WriteI32LE(ms, assets.Count);
                for (int i = 0; i < assets.Count; i++)
                {
                    WriteI32LE(ms, 0);          // m_FileID
                    WriteI64LE(ms, 2L + i);     // m_PathID
                }

                // m_Container
                WriteI32LE(ms, assets.Count);
                for (int i = 0; i < assets.Count; i++)
                {
                    WriteAlignedString(ms, assets[i].ContainerKey ?? string.Empty);
                    WriteI32LE(ms, i);          // preloadIndex
                    WriteI32LE(ms, 1);          // preloadSize
                    WriteI32LE(ms, 0);          // asset.m_FileID
                    WriteI64LE(ms, 2L + i);     // asset.m_PathID
                }

                // m_MainAsset (preloadIndex, preloadSize, fileID, pathID = 20 zero bytes)
                ms.Write(new byte[20], 0, 20);
                // m_RuntimeCompatibility
                WriteU32LE(ms, 1);
                // m_AssetBundleName
                WriteAlignedString(ms, bundleName);
                // m_Dependencies (0)
                WriteI32LE(ms, 0);
                // m_IsStreamedSceneAssetBundle (bool + align4 = 4 bytes)
                WriteI32LE(ms, 0);
                // m_ExplicitDataLayout
                WriteI32LE(ms, 0);
                // m_PathFlags
                WriteI32LE(ms, 7);
                // m_SceneHashes (0)
                WriteI32LE(ms, 0);

                return ms.ToArray();
            }
        }

        private static byte[] BuildTextAssetObject(string name, byte[] data)
        {
            using (var ms = new MemoryStream())
            {
                WriteAlignedString(ms, name ?? string.Empty);
                WriteI32LE(ms, data != null ? data.Length : 0);
                if (data != null && data.Length > 0)
                    ms.Write(data, 0, data.Length);
                AlignStream(ms, 4);
                return ms.ToArray();
            }
        }

        private static void WriteAlignedString(Stream s, string text)
        {
            byte[] utf8 = Encoding.UTF8.GetBytes(text ?? string.Empty);
            WriteI32LE(s, utf8.Length);
            if (utf8.Length > 0) s.Write(utf8, 0, utf8.Length);
            AlignStream(s, 4);
        }

        private static void AlignStream(Stream s, int align)
        {
            long mod = s.Position % align;
            if (mod != 0)
            {
                int pad = align - (int)mod;
                for (int i = 0; i < pad; i++) s.WriteByte(0);
            }
        }

        private static string ReadCStr(byte[] b, ref int pos)
        {
            int start = pos;
            while (pos < b.Length && b[pos] != 0) pos++;
            string s = Encoding.UTF8.GetString(b, start, pos - start);
            if (pos < b.Length) pos++;
            return s;
        }

        private static void WriteCStr(Stream s, string str)
        {
            byte[] b = Encoding.UTF8.GetBytes(str);
            s.Write(b, 0, b.Length);
            s.WriteByte(0);
        }

        private static ushort ReadU16BE(byte[] b, ref int p)
        {
            ushort v = (ushort)((b[p] << 8) | b[p + 1]); p += 2; return v;
        }
        private static uint ReadU32BE(byte[] b, ref int p)
        {
            uint v = ((uint)b[p] << 24) | ((uint)b[p + 1] << 16) | ((uint)b[p + 2] << 8) | b[p + 3]; p += 4; return v;
        }
        private static ulong ReadU64BE(byte[] b, ref int p)
        {
            ulong hi = ReadU32BE(b, ref p); ulong lo = ReadU32BE(b, ref p); return (hi << 32) | lo;
        }
        private static short ReadI16LE(byte[] b, ref int p)
        {
            short v = (short)(b[p] | (b[p + 1] << 8)); p += 2; return v;
        }
        private static int ReadI32LE(byte[] b, ref int p)
        {
            int v = b[p] | (b[p + 1] << 8) | (b[p + 2] << 16) | (b[p + 3] << 24); p += 4; return v;
        }
        private static uint ReadU32LE(byte[] b, ref int p)
        {
            uint v = (uint)(b[p] | (b[p + 1] << 8) | (b[p + 2] << 16) | (b[p + 3] << 24)); p += 4; return v;
        }
        private static long ReadI64LE(byte[] b, ref int p)
        {
            uint lo = ReadU32LE(b, ref p); uint hi = ReadU32LE(b, ref p); return (long)(((ulong)hi << 32) | lo);
        }
        private static ulong ReadU64LE(byte[] b, ref int p)
        {
            uint lo = ReadU32LE(b, ref p); uint hi = ReadU32LE(b, ref p); return ((ulong)hi << 32) | lo;
        }

        private static void WriteU16BE(Stream s, ushort v)
        {
            s.WriteByte((byte)(v >> 8)); s.WriteByte((byte)(v & 0xFF));
        }
        private static void WriteU32BE(Stream s, uint v)
        {
            s.WriteByte((byte)(v >> 24)); s.WriteByte((byte)((v >> 16) & 0xFF));
            s.WriteByte((byte)((v >> 8) & 0xFF)); s.WriteByte((byte)(v & 0xFF));
        }
        private static void WriteU64BE(Stream s, ulong v)
        {
            WriteU32BE(s, (uint)(v >> 32)); WriteU32BE(s, (uint)(v & 0xFFFFFFFF));
        }
        private static void WriteI32LE(Stream s, int v)
        {
            s.WriteByte((byte)(v & 0xFF)); s.WriteByte((byte)((v >> 8) & 0xFF));
            s.WriteByte((byte)((v >> 16) & 0xFF)); s.WriteByte((byte)((v >> 24) & 0xFF));
        }
        private static void WriteU32LE(Stream s, uint v)
        {
            s.WriteByte((byte)(v & 0xFF)); s.WriteByte((byte)((v >> 8) & 0xFF));
            s.WriteByte((byte)((v >> 16) & 0xFF)); s.WriteByte((byte)((v >> 24) & 0xFF));
        }
        private static void WriteI64LE(Stream s, long v)
        {
            WriteU64LE(s, (ulong)v);
        }
        private static void WriteU64LE(Stream s, ulong v)
        {
            WriteU32LE(s, (uint)(v & 0xFFFFFFFF)); WriteU32LE(s, (uint)(v >> 32));
        }
    }

    public class SongWorkItem
    {
        public string TjaPath { get; set; }
        public string SongDir { get; set; }
        public string BaseName { get; set; }
        public string WavePath { get; set; }
        public string SongId { get; set; }
        public string SongUpper { get; set; }
        public string SongFileName { get; set; }
        public string PreviewFileName { get; set; }
        public int UniqueId { get; set; }
        public string BundleFileName { get; set; }
        public int SongDelay { get; set; }
        public double DemoStart { get; set; }
        public bool SkipPreviewAudio { get; set; }
        public bool IncludeNonStandard { get; set; }
        public bool Skip2PFumen { get; set; }
        public bool SkipPracticeCsv { get; set; }
        public string TmpBundlePath { get; set; }
        public string OutPresongDir { get; set; }
        public string TmpWorkRoot { get; set; }
        public string SourceDir { get; set; }

        public string TDefault { get; set; }
        public string TEn { get; set; }
        public string TTw { get; set; }
        public string TCn { get; set; }
        public string TKo { get; set; }
        public string SDefault { get; set; }
        public string SEn { get; set; }
        public string STw { get; set; }
        public string SCn { get; set; }
        public string SKo { get; set; }
        public int[] Stars { get; set; }
        public int[] Shinuchi { get; set; }
        public bool[] Branches { get; set; }
    }

    public class SongWorkResult
    {
        public SongWorkItem Item { get; set; }
        public bool Success { get; set; }
        public bool Excluded { get; set; }
        public string ErrorMessage { get; set; }
        public int GenreNo { get; set; }
        public long BundleSize { get; set; }
    }

    public class BundleWriteJob
    {
        public string OutPath { get; set; }
        public string BundleName { get; set; }
        public string ContainerKey { get; set; }
        public string AssetName { get; set; }
        public byte[] Data { get; set; }
    }

    public class ConverterReflectContext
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

    public static class ParallelSongConverter
    {
        private static readonly Regex ExcludedRegex = new Regex(@"(taiko\s*tower|live\s*festival|道場|段位|dan-?i|dojo|tower)", RegexOptions.IgnoreCase | RegexOptions.Compiled);
        private static readonly Regex ExcludedGenreTokenRegex = new Regex(@"(taiko\s*tower|live\s*festival|道場|段位|dan-?i|dojo|tower|^08\b|^10\b)", RegexOptions.IgnoreCase | RegexOptions.Compiled);
        private static readonly UTF8Encoding Utf8Bom = new UTF8Encoding(true);
        private static readonly object CriLock = new object();

        private static object GetMemberValue(object obj, string name)
        {
            if (obj == null) return null;
            var t = obj.GetType();
            var f = t.GetField(name, BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance);
            if (f != null) return f.GetValue(obj);
            var p = t.GetProperty(name, BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance);
            if (p != null) return p.GetValue(obj, null);
            throw new MissingMemberException(t.FullName, name);
        }

        public static bool IsExcluded(string sourceDir, string tjaPath, string tjaGenre)
        {
            string dirPart = "";
            if (!string.IsNullOrWhiteSpace(sourceDir) && Directory.Exists(sourceDir))
            {
                string rel = Path.GetRelativePath(sourceDir, tjaPath);
                if (!rel.StartsWith("..", StringComparison.Ordinal))
                    dirPart = Path.GetDirectoryName(rel) ?? "";
            }
            if (string.IsNullOrEmpty(dirPart))
            {
                string d = Path.GetDirectoryName(tjaPath) ?? "";
                string p1 = Path.GetFileName(d);
                string pd = Path.GetDirectoryName(d) ?? "";
                string p2 = Path.GetFileName(pd);
                dirPart = p2 + "/" + p1;
            }
            if (ExcludedRegex.IsMatch(dirPart)) return true;
            if (!string.IsNullOrWhiteSpace(tjaGenre) && ExcludedRegex.IsMatch(tjaGenre)) return true;
            return false;
        }

        public static int ResolveGenreNo(string folderPath, string tjaGenre)
        {
            string parentDir = Path.GetDirectoryName(folderPath) ?? "";
            var candidates = new[]
            {
                Path.GetFileName(parentDir),
                tjaGenre,
                Path.GetFileName(folderPath)
            };

            foreach (string raw in candidates)
            {
                if (string.IsNullOrWhiteSpace(raw)) continue;
                if (ExcludedGenreTokenRegex.IsMatch(raw)) return -1;

                string clean = Regex.Replace(raw, @"^\d+[\.\s_\-]*", "").Trim().ToLowerInvariant();
                if (Regex.IsMatch(clean, @"^(pop|pops|j-?pop|ポップス)$")) return 0;
                if (Regex.IsMatch(clean, @"^(anime|アニメ)$")) return 1;
                if (Regex.IsMatch(clean, @"^(vocaloid|ボーカロイド|ボカロ)$")) return 2;
                if (Regex.IsMatch(clean, @"^(children|kids|folk|variety|touhou|children\s+and\s+folk|バラエティ|どうよう|キッズ|東方)")) return 3;
                if (Regex.IsMatch(clean, @"^(classic|classical|クラシック)")) return 5;
                if (Regex.IsMatch(clean, @"^(game|game\s+music|ゲーム)")) return 6;
                if (Regex.IsMatch(clean, @"^(namco|namco\s+original|ナムコ)")) return 7;

                string trimmed = raw.Trim();
                if (Regex.IsMatch(trimmed, @"^01(\s|$)")) return 0;
                if (Regex.IsMatch(trimmed, @"^02(\s|$)")) return 1;
                if (Regex.IsMatch(trimmed, @"^03(\s|$)")) return 2;
                if (Regex.IsMatch(trimmed, @"^04(\s|$)")) return 3;
                if (Regex.IsMatch(trimmed, @"^09(\s|$)")) return 7;
            }
            return -1;
        }

        private static byte[] UpdateAcbCueName(ConverterReflectContext ctx, string acbPath, string cueName)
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

        private static byte[] ConvertAudioToAcbBytes(ConverterReflectContext ctx, string wavePath, string cueName, bool isPreview, int offsetMs, string songWorkDir)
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

        public static List<SongWorkResult> ConvertAll(
            IList<SongWorkItem> items,
            ConverterReflectContext ctx,
            byte[] typeBlob49,
            byte[] typeBlob142,
            int maxParallel,
            int preDoneCount,
            int totalInputCount)
        {
            var results = new ConcurrentBag<SongWorkResult>();
            if (items == null || items.Count == 0) return new List<SongWorkResult>();

            int dop = Math.Max(1, maxParallel);
            int processed = 0;
            object logLock = new object();

            var courseMap = new Dictionary<string, string>(StringComparer.Ordinal)
            {
                { "Easy", "e" },
                { "Normal", "n" },
                { "Hard", "h" },
                { "Oni", "m" },
                { "Edit", "x" },
                { "Ura", "x" }
            };

            Parallel.ForEach(items, new ParallelOptions { MaxDegreeOfParallelism = dop }, item =>
            {
                var res = new SongWorkResult { Item = item };
                string songWorkDir = Path.Combine(item.TmpWorkRoot, item.SongId);
                try
                {
                    object parsed = ctx.ParseTja.Invoke(null, new object[] { item.TjaPath });
                    var courses = (IDictionary)GetMemberValue(parsed, "courses");
                    if (courses == null || courses.Count == 0)
                    {
                        res.Excluded = true;
                        res.ErrorMessage = "Skipping '" + item.BaseName + "' (no valid courses)";
                        results.Add(res);
                        return;
                    }

                    object meta = GetMemberValue(parsed, "metadata");
                    string tjaGenre = (string)GetMemberValue(meta, "genre") ?? "";
                    int genreNo = ResolveGenreNo(item.SongDir, tjaGenre);
                    if (!item.IncludeNonStandard)
                    {
                        if (IsExcluded(item.SourceDir, item.TjaPath, tjaGenre) || genreNo < 0)
                        {
                            res.Excluded = true;
                            res.ErrorMessage = "[Exclude] '" + item.BaseName + "' (unsupported or unknown genre: '" + tjaGenre + "')";
                            results.Add(res);
                            return;
                        }
                    }
                    else if (genreNo < 0)
                    {
                        genreNo = 0;
                    }
                    res.GenreNo = genreNo;

                    var fumenBytesMap = new Dictionary<string, byte[]>(StringComparer.Ordinal);
                    var fcList = (IList)Activator.CreateInstance(typeof(List<>).MakeGenericType(ctx.FumenCourseType));

                    foreach (DictionaryEntry de in courses)
                    {
                        string ck = (string)de.Key;
                        string suffix;
                        if (!courseMap.TryGetValue(ck, out suffix)) continue;
                        object fc = ctx.ConvertTjaToFumen.Invoke(null, new object[] { ck, de.Value, true });
                        ctx.FixDkNoteTypesCourse.Invoke(null, new object[] { fc });
                        fcList.Add(fc);
                        fumenBytesMap[suffix] = (byte[])ctx.GetFumenBytes.Invoke(null, new object[] { fc });
                    }

                    byte[] fallbackBytes = null;
                    foreach (string pref in new[] { "m", "h", "n", "e", "x" })
                    {
                        if (fumenBytesMap.TryGetValue(pref, out fallbackBytes)) break;
                    }
                    if (fallbackBytes == null)
                    {
                        res.Excluded = true;
                        res.ErrorMessage = "Skipping '" + item.BaseName + "' (no supported difficulty)";
                        results.Add(res);
                        return;
                    }

                    string[] p2Suffixes = item.Skip2PFumen ? new[] { "" } : new[] { "", "_1", "_2" };
                    var bundleAssets = new List<BundleAsset>(20);
                    foreach (string reqSuffix in new[] { "e", "n", "h", "m" })
                    {
                        byte[] bytes;
                        if (!fumenBytesMap.TryGetValue(reqSuffix, out bytes)) bytes = fallbackBytes;
                        foreach (string p2 in p2Suffixes)
                        {
                            string aName = item.SongId + "_" + reqSuffix + p2;
                            bundleAssets.Add(new BundleAsset
                            {
                                ContainerKey = "assets/assetbundleassets/fumen/" + item.SongId + "/" + aName + ".bytes",
                                AssetName = aName,
                                Data = bytes
                            });
                        }
                    }
                    byte[] uraBytes;
                    if (fumenBytesMap.TryGetValue("x", out uraBytes))
                    {
                        foreach (string p2 in p2Suffixes)
                        {
                            string aName = item.SongId + "_x" + p2;
                            bundleAssets.Add(new BundleAsset
                            {
                                ContainerKey = "assets/assetbundleassets/fumen/" + item.SongId + "/" + aName + ".bytes",
                                AssetName = aName,
                                Data = uraBytes
                            });
                        }
                    }

                    if (!item.SkipPracticeCsv)
                    {
                        string csvText = (string)ctx.GenerateCsv.Invoke(null, new object[] { fcList, item.SongId, item.WavePath });
                        byte[] preamble = Utf8Bom.GetPreamble();
                        byte[] csvBody = Utf8Bom.GetBytes(csvText ?? "");
                        byte[] csvBytes = new byte[preamble.Length + csvBody.Length];
                        Buffer.BlockCopy(preamble, 0, csvBytes, 0, preamble.Length);
                        Buffer.BlockCopy(csvBody, 0, csvBytes, preamble.Length, csvBody.Length);

                        foreach (string ext in new[] { "bytes", "csv" })
                        {
                            bundleAssets.Add(new BundleAsset
                            {
                                ContainerKey = "assets/assetbundleassets/csv/" + item.SongId + "." + ext,
                                AssetName = item.SongId,
                                Data = csvBytes
                            });
                        }
                    }

                    string waveBase = Path.GetFileNameWithoutExtension(item.WavePath);
                    string localAcb = Path.Combine(item.SongDir, waveBase + ".acb");
                    string localPreviewAcb = Path.Combine(item.SongDir, "P" + waveBase + ".acb");

                    byte[] acbBytes = File.Exists(localAcb)
                        ? UpdateAcbCueName(ctx, localAcb, item.SongFileName)
                        : ConvertAudioToAcbBytes(ctx, item.WavePath, item.SongFileName, false, item.SongDelay, songWorkDir);

                    bundleAssets.Add(new BundleAsset
                    {
                        ContainerKey = "assets/assetbundleassets/sound/song/song_" + item.SongId + "_acb.bytes",
                        AssetName = item.SongFileName + "_acb",
                        Data = acbBytes
                    });

                    if (!item.SkipPreviewAudio)
                    {
                        byte[] previewAcbBytes = File.Exists(localPreviewAcb)
                            ? UpdateAcbCueName(ctx, localPreviewAcb, item.PreviewFileName)
                            : ConvertAudioToAcbBytes(ctx, item.WavePath, item.PreviewFileName, true, (int)(item.DemoStart * 1000.0), songWorkDir);
                        File.WriteAllBytes(Path.Combine(item.OutPresongDir, item.PreviewFileName + ".acb"), previewAcbBytes);
                    }

                    UnityFsHelper.WriteBundle(item.TmpBundlePath, item.BundleFileName + ".unity3d", bundleAssets, typeBlob49, typeBlob142);
                    res.BundleSize = new FileInfo(item.TmpBundlePath).Length;
                    res.Success = true;
                    results.Add(res);
                }
                catch (Exception ex)
                {
                    if (!string.IsNullOrEmpty(item.TmpBundlePath) && File.Exists(item.TmpBundlePath))
                    {
                        try { File.Delete(item.TmpBundlePath); } catch { }
                    }
                    var inner = ex.InnerException != null ? ex.InnerException : ex;
                    res.ErrorMessage = "Failed to convert '" + item.TjaPath + "': " + inner.Message + " @ " + inner.StackTrace;
                    results.Add(res);
                }
                finally
                {
                    if (Directory.Exists(songWorkDir))
                    {
                        try { Directory.Delete(songWorkDir, true); } catch { }
                    }
                    int cur = preDoneCount + Interlocked.Increment(ref processed);
                    lock (logLock)
                    {
                        if (res.Success)
                            Console.WriteLine("[" + cur + "/" + totalInputCount + "] Converted '" + item.BaseName + "' -> " + item.SongId + " (uid=" + item.UniqueId + ", " + item.BundleFileName + ")");
                        else if (!string.IsNullOrEmpty(res.ErrorMessage))
                            Console.WriteLine(res.ErrorMessage);
                        Console.WriteLine("PROGRESS:" + cur + "/" + totalInputCount);
                    }
                }
            });

            return results.OrderBy(r => r.Item.UniqueId).ToList();
        }

        public static void WriteBundlesParallel(IList<BundleWriteJob> jobs, byte[] typeBlob49, byte[] typeBlob142)
        {
            if (jobs == null || jobs.Count == 0) return;
            Parallel.ForEach(jobs, job =>
            {
                var assets = new List<BundleAsset>(1)
                {
                    new BundleAsset
                    {
                        ContainerKey = job.ContainerKey,
                        AssetName = job.AssetName,
                        Data = job.Data
                    }
                };
                UnityFsHelper.WriteBundle(job.OutPath, job.BundleName, assets, typeBlob49, typeBlob142);
            });
        }
    }

    public class TjaPreScanItem
    {
        public string TjaPath { get; set; }
        public string SongDir { get; set; }
        public string BaseName { get; set; }
        public bool Excluded { get; set; }
        public bool Success { get; set; }
        public string ErrorMessage { get; set; }
        public uint FileHash { get; set; }
        public string Wave { get; set; }
        public int SongDelay { get; set; }
        public double DemoStart { get; set; }
        public string TDefault { get; set; }
        public string TEn { get; set; }
        public string TTw { get; set; }
        public string TCn { get; set; }
        public string TKo { get; set; }
        public string SDefault { get; set; }
        public string SEn { get; set; }
        public string STw { get; set; }
        public string SCn { get; set; }
        public string SKo { get; set; }
        public int[] Stars { get; set; }
        public int[] Shinuchi { get; set; }
        public bool[] Branches { get; set; }
    }

    public static class TjaQuickMetaReader
    {
        private static readonly UTF8Encoding StrictUtf8 = new UTF8Encoding(false, true);
        private static readonly Regex TagRegex = new Regex(@"</?(?:font|color|size|b|i|u|s|mark|mspace)(?:=[^>]*)?>", RegexOptions.IgnoreCase | RegexOptions.Compiled);

        static TjaQuickMetaReader()
        {
            Encoding.RegisterProvider(CodePagesEncodingProvider.Instance);
        }

        private static string StripTags(string text)
        {
            return string.IsNullOrEmpty(text) ? "" : TagRegex.Replace(text, "").Trim();
        }

        private static Func<object, object> BuildGetter(Type t, string name)
        {
            const BindingFlags flags = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Instance;
            var f = t.GetField(name, flags);
            if (f != null) return obj => f.GetValue(obj);
            var p = t.GetProperty(name, flags);
            if (p != null) return obj => p.GetValue(obj, null);
            return _ => null;
        }

        private static int[] ToIntArray5(object val)
        {
            int[] arr = new int[5];
            var list = val as IList;
            if (list != null)
            {
                int n = Math.Min(5, list.Count);
                for (int i = 0; i < n; i++) arr[i] = Convert.ToInt32(list[i]);
            }
            return arr;
        }

        private static bool[] ToBoolArray5(object val)
        {
            bool[] arr = new bool[5];
            var list = val as IList;
            if (list != null)
            {
                int n = Math.Min(5, list.Count);
                for (int i = 0; i < n; i++) arr[i] = Convert.ToBoolean(list[i]);
            }
            return arr;
        }

        public static TjaPreScanItem[] PreScanParallel(
            IList<string> tjaPaths,
            string sourceDir,
            bool includeNonStandard,
            MethodInfo fromFileMethod,
            int maxParallel)
        {
            if (tjaPaths == null || tjaPaths.Count == 0)
                return new TjaPreScanItem[0];

            Type infoType = fromFileMethod.ReturnType;
            var getHash = BuildGetter(infoType, "FileHash");
            var getTitleJa = BuildGetter(infoType, "TitleJA");
            var getTitle = BuildGetter(infoType, "Title");
            var getTitleEn = BuildGetter(infoType, "TitleEN");
            var getTitleTw = BuildGetter(infoType, "TitleTW");
            var getTitleCn = BuildGetter(infoType, "TitleCN");
            var getTitleKo = BuildGetter(infoType, "TitleKO");
            var getSubJa = BuildGetter(infoType, "SubtitleJA");
            var getSub = BuildGetter(infoType, "Subtitle");
            var getSubEn = BuildGetter(infoType, "SubtitleEN");
            var getSubTw = BuildGetter(infoType, "SubtitleTW");
            var getSubCn = BuildGetter(infoType, "SubtitleCN");
            var getSubKo = BuildGetter(infoType, "SubtitleKO");
            var getWave = BuildGetter(infoType, "Wave");
            var getDelay = BuildGetter(infoType, "SongDelay");
            var getDemo = BuildGetter(infoType, "DemoStart");
            var getStars = BuildGetter(infoType, "Stars");
            var getShinuchi = BuildGetter(infoType, "ShinuchiScores");
            var getBranches = BuildGetter(infoType, "Branches");

            var output = new TjaPreScanItem[tjaPaths.Count];
            int dop = Math.Max(1, maxParallel);

            Parallel.For(0, tjaPaths.Count, new ParallelOptions { MaxDegreeOfParallelism = dop }, i =>
            {
                string path = tjaPaths[i];
                var item = new TjaPreScanItem
                {
                    TjaPath = path,
                    SongDir = Path.GetDirectoryName(path) ?? "",
                    BaseName = Path.GetFileNameWithoutExtension(path) ?? ""
                };
                try
                {
                    if (!includeNonStandard && ParallelSongConverter.IsExcluded(sourceDir, path, ""))
                    {
                        item.Excluded = true;
                        output[i] = item;
                        return;
                    }

                    object info = fromFileMethod.Invoke(null, new object[] { path });
                    if (info == null)
                        throw new InvalidOperationException("TjaSongInfo.FromFile returned null.");

                    item.FileHash = Convert.ToUInt32(getHash(info));
                    item.Wave = (string)getWave(info) ?? "";
                    item.SongDelay = Convert.ToInt32(getDelay(info));
                    item.DemoStart = Convert.ToDouble(getDemo(info));

                    string tRawJa = (string)getTitleJa(info);
                    string tDef = StripTags(!string.IsNullOrEmpty(tRawJa) ? tRawJa : (string)getTitle(info));
                    string tEn = StripTags((string)getTitleEn(info));
                    string tTw = StripTags((string)getTitleTw(info));
                    string tCn = StripTags((string)getTitleCn(info));
                    string tKo = StripTags((string)getTitleKo(info));
                    item.TDefault = tDef;
                    item.TEn = !string.IsNullOrEmpty(tEn) ? tEn : tDef;
                    item.TTw = !string.IsNullOrEmpty(tTw) ? tTw : tDef;
                    item.TCn = !string.IsNullOrEmpty(tCn) ? tCn : tDef;
                    item.TKo = !string.IsNullOrEmpty(tKo) ? tKo : tDef;

                    string sRawJa = (string)getSubJa(info);
                    string sDef = StripTags(!string.IsNullOrEmpty(sRawJa) ? sRawJa : (string)getSub(info));
                    string sEn = StripTags((string)getSubEn(info));
                    string sTw = StripTags((string)getSubTw(info));
                    string sCn = StripTags((string)getSubCn(info));
                    string sKo = StripTags((string)getSubKo(info));
                    item.SDefault = sDef;
                    item.SEn = !string.IsNullOrEmpty(sEn) ? sEn : sDef;
                    item.STw = !string.IsNullOrEmpty(sTw) ? sTw : sDef;
                    item.SCn = !string.IsNullOrEmpty(sCn) ? sCn : sDef;
                    item.SKo = !string.IsNullOrEmpty(sKo) ? sKo : sDef;

                    item.Stars = ToIntArray5(getStars(info));
                    item.Shinuchi = ToIntArray5(getShinuchi(info));
                    item.Branches = ToBoolArray5(getBranches(info));
                    item.Success = true;
                }
                catch (Exception ex)
                {
                    var inner = ex.InnerException != null ? ex.InnerException : ex;
                    item.ErrorMessage = inner.Message;
                    item.Success = false;
                }
                output[i] = item;
            });

            return output;
        }

        public static Dictionary<string, string> ComputeSongIdsParallel(IList<string> tjaPaths, MethodInfo murmurHashMethod)
        {
            var result = new ConcurrentDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            if (tjaPaths == null || tjaPaths.Count == 0 || murmurHashMethod == null)
                return new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);

            Parallel.ForEach(tjaPaths, path =>
            {
                try
                {
                    if (string.IsNullOrEmpty(path) || !File.Exists(path)) return;
                    byte[] bytes = File.ReadAllBytes(path);
                    uint hash = Convert.ToUInt32(murmurHashMethod.Invoke(null, new object[] { bytes }));
                    result[path] = "tja" + hash.ToString("x8");
                }
                catch { }
            });

            return new Dictionary<string, string>(result, StringComparer.OrdinalIgnoreCase);
        }

        public static Dictionary<string, string> ReadQuickTitles(IList<string> tjaPaths, bool preferEnglish = false)
        {
            var result = new ConcurrentDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            if (tjaPaths == null || tjaPaths.Count == 0)
                return new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);

            var sjis = Encoding.GetEncoding(932);
            Parallel.ForEach(tjaPaths, path =>
            {
                try
                {
                    if (string.IsNullOrEmpty(path) || !File.Exists(path)) return;
                    byte[] buf = new byte[4096];
                    int read;
                    using (var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                    {
                        read = fs.Read(buf, 0, buf.Length);
                    }
                    if (read <= 0) return;

                    string text;
                    if (read >= 3 && buf[0] == 0xEF && buf[1] == 0xBB && buf[2] == 0xBF)
                    {
                        text = Encoding.UTF8.GetString(buf, 3, read - 3);
                    }
                    else
                    {
                        try { text = StrictUtf8.GetString(buf, 0, read); }
                        catch { text = sjis.GetString(buf, 0, read); }
                    }

                    string title = null;
                    string titleJa = null;
                    string titleEn = null;
                    using (var sr = new StringReader(text))
                    {
                        string line;
                        int lines = 0;
                        while ((line = sr.ReadLine()) != null && lines < 45)
                        {
                            lines++;
                            string t = line.Trim();
                            if (t.StartsWith("#START", StringComparison.OrdinalIgnoreCase) ||
                                t.StartsWith("COURSE:", StringComparison.OrdinalIgnoreCase))
                                break;
                            if (t.StartsWith("TITLEJA:", StringComparison.OrdinalIgnoreCase))
                                titleJa = t.Substring(8).Trim();
                            else if (t.StartsWith("TITLE:", StringComparison.OrdinalIgnoreCase))
                                title = t.Substring(6).Trim();
                            else if (t.StartsWith("TITLEEN:", StringComparison.OrdinalIgnoreCase))
                                titleEn = t.Substring(8).Trim();
                        }
                    }

                    string chosen = StripTags(preferEnglish
                        ? (!string.IsNullOrEmpty(titleEn) ? titleEn
                            : (!string.IsNullOrEmpty(title) ? title : titleJa))
                        : (!string.IsNullOrEmpty(titleJa) ? titleJa
                            : (!string.IsNullOrEmpty(title) ? title : titleEn)));
                    if (!string.IsNullOrEmpty(chosen))
                    {
                        result[path] = chosen;
                    }
                }
                catch { }
            });

            return new Dictionary<string, string>(result, StringComparer.OrdinalIgnoreCase);
        }
    }
}
