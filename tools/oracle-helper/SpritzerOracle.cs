// spritzer-oracle: ponte fra spritzer e il driver gestito di Oracle (Oracle.ManagedDataAccess),
// senza Instant Client. Compilato da build.rs con il csc.exe di .NET Framework 4 (C# 5, niente
// dipendenze in compilazione: il driver si carica per riflessione e si usa con le classi astratte
// di ADO.NET, System.Data.Common).
//
// Uso: spritzer-oracle.exe <percorso di Oracle.ManagedDataAccess.dll>
//
// Protocollo: una richiesta JSON per riga su stdin, risposte JSON per riga su stdout (UTF-8).
// All'avvio, caricato il driver, l'helper manda {"ev":"ready"} (spritzer può avviarlo in anticipo
// e mandare "open" più tardi). Ogni richiesta finisce con una sola risposta terminale: "opened",
// "end", "catalog", "schemaColumns" o "error".
//   {"op":"open","dataSource":"..","user":"..","password":".."}  -> opened {version,ms}
//   {"op":"run","sql":"..","limit":n,"maxCell":n,"timeout":s,"canPark":b}
//        -> columns {cols:[{name,type,net}]}? rows {rows:[[..]]}* end {rows,truncated,more,affected,execMs,fetchMs}
//   {"op":"more","limit":n,"maxCell":n}                           -> rows* end
//   {"op":"cancel"}   annulla il comando in corso (nessuna risposta)
//   {"op":"close"}    esce
// Catalogo: su una **seconda connessione** in un thread a parte (aperta al primo uso con le stesse
// credenziali), così non blocca mai le query. Le risposte hanno "tag":"cat".
//   {"op":"catalog","maxTables":n,"maxColumns":n}
//        -> catalog {defaultSchema,tables:[[owner,name,kind]],columns:[[owner,table,col,type]],truncated,openMs,ms}
//           tabelle e viste di tutti gli schemi, colonne solo dello schema corrente
//   {"op":"columns","schema":"..","maxColumns":n} -> schemaColumns {schema,columns:[[table,col,type]],truncated,ms}
//   errori del catalogo: error {tag:"cat",op,schema?,message}

using System;
using System.Collections.Generic;
using System.Data;
using System.Data.Common;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;

static class Program
{
    const int Batch = 256;
    // Byte chiesti al server per giro di lettura: al più così (righe larghe) e almeno così.
    const long MaxFetchBytes = 16L << 20;
    const long MinFetchBytes = 256L << 10;

    static readonly JavaScriptSerializer Json = new JavaScriptSerializer { MaxJsonLength = int.MaxValue, RecursionLimit = 16 };
    static readonly object OutLock = new object();
    static StreamWriter Out;

    static readonly object CmdLock = new object();
    static DbCommand Running;
    static volatile bool Cancelled;

    static Type ConnType;
    static DbConnection Conn;
    // Stringa di connessione (con la password): solo in questo processo, per la connessione del catalogo.
    static string ConnString;
    // Risultato lasciato aperto per "more".
    static DbCommand ParkedCmd;
    static DbDataReader Parked;
    // Colonne del risultato aperto (come leggere ogni cella).
    static int[] ParkedKinds;

    static readonly Queue<Dictionary<string, object>> Requests = new Queue<Dictionary<string, object>>();
    static readonly Queue<Dictionary<string, object>> CatRequests = new Queue<Dictionary<string, object>>();
    static Thread CatThread;
    static DbConnection CatConn;

    static int Main(string[] args)
    {
        Out = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false));
        Out.NewLine = "\n";
        if (args.Length < 1)
        {
            Send(Err("manca il percorso di Oracle.ManagedDataAccess.dll"));
            return 2;
        }
        StartJitProfile(args[0]);
        try
        {
            Assembly asm = Assembly.LoadFrom(args[0]);
            ConnType = asm.GetType("Oracle.ManagedDataAccess.Client.OracleConnection", true);
        }
        catch (Exception e)
        {
            Send(Err("driver Oracle non caricato: " + Message(e)));
            return 3;
        }
        Send(Ev("ready"));
        // Riscaldamento mentre si aspetta "open": costruttori statici e parser della stringa di
        // connessione del driver compilati prima del login.
        Thread warm = new Thread(WarmUp);
        warm.IsBackground = true;
        warm.Start();
        Thread reader = new Thread(ReadInput);
        reader.IsBackground = true;
        reader.Start();
        while (true)
        {
            Dictionary<string, object> req;
            lock (Requests)
            {
                while (Requests.Count == 0)
                    Monitor.Wait(Requests);
                req = Requests.Dequeue();
            }
            if (req == null)
                break;
            string op = Str(req, "op");
            if (op == "close")
                break;
            try
            {
                Handle(op, req);
            }
            catch (Exception e)
            {
                Send(Err(Message(e)));
            }
        }
        ClosePark();
        if (Conn != null)
        {
            try { Conn.Close(); } catch { }
        }
        lock (CatRequests)
        {
            if (CatConn != null)
            {
                try { CatConn.Close(); } catch { }
            }
        }
        return 0;
    }

    // JIT multi-core di .NET 4.5: il profilo dell'avvio precedente (accanto al driver) fa compilare
    // in anticipo, su altri core, i metodi che serviranno. Senza permessi particolari; se la cartella
    // non è scrivibile non succede nulla.
    static void StartJitProfile(string dll)
    {
        try
        {
            string dir = Path.GetDirectoryName(Path.GetFullPath(dll));
            System.Runtime.ProfileOptimization.SetProfileRoot(dir);
            System.Runtime.ProfileOptimization.StartProfile("spritzer-oracle.jitprofile");
        }
        catch { }
    }

    static void WarmUp()
    {
        try
        {
            DbConnection c = (DbConnection)Activator.CreateInstance(ConnType);
            c.ConnectionString = "Data Source=(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=localhost)(PORT=1521))(CONNECT_DATA=(SID=X)));User Id=\"u\";Password=\"p\";";
            DbCommand cmd = c.CreateCommand();
            cmd.CommandText = "SELECT 1 FROM DUAL";
            Prop(cmd, "FetchSize");
            Prop(cmd, "InitialLOBFetchSize");
            Prop(cmd, "InitialLONGFetchSize");
            cmd.Dispose();
            c.Dispose();
        }
        catch { }
    }

    // Thread di lettura: "cancel" agisce subito sul comando in corso, il catalogo va al suo thread,
    // il resto in coda.
    static void ReadInput()
    {
        StreamReader input = new StreamReader(Console.OpenStandardInput(), new UTF8Encoding(false));
        while (true)
        {
            string line;
            try { line = input.ReadLine(); }
            catch { line = null; }
            if (line == null)
                break;
            if (line.Trim().Length == 0)
                continue;
            Dictionary<string, object> req;
            try { req = Json.Deserialize<Dictionary<string, object>>(line); }
            catch { continue; }
            string op = Str(req, "op");
            if (op == "cancel")
            {
                Cancelled = true;
                lock (CmdLock)
                {
                    if (Running != null)
                    {
                        try { Running.Cancel(); } catch { }
                    }
                }
                continue;
            }
            if (op == "catalog" || op == "columns")
            {
                lock (CatRequests)
                {
                    CatRequests.Enqueue(req);
                    Monitor.Pulse(CatRequests);
                    if (CatThread == null)
                    {
                        CatThread = new Thread(CatalogLoop);
                        CatThread.IsBackground = true;
                        CatThread.Start();
                    }
                }
                continue;
            }
            lock (Requests)
            {
                Requests.Enqueue(req);
                Monitor.Pulse(Requests);
            }
        }
        // stdin chiuso (spritzer uscito): si esce.
        lock (Requests)
        {
            Requests.Enqueue(null);
            Monitor.Pulse(Requests);
        }
    }

    static void Handle(string op, Dictionary<string, object> req)
    {
        Cancelled = false;
        switch (op)
        {
            case "open": Open(req); break;
            case "run": Run(req); break;
            case "more": More(req); break;
            default: Send(Err("comando sconosciuto: " + op)); break;
        }
    }

    static void Open(Dictionary<string, object> req)
    {
        if (Conn != null)
        {
            try { Conn.Close(); } catch { }
            Conn = null;
        }
        DbConnection c = (DbConnection)Activator.CreateInstance(ConnType);
        StringBuilder cs = new StringBuilder();
        cs.Append("Data Source=").Append(Str(req, "dataSource")).Append(";");
        string user = Str(req, "user");
        if (user.Length > 0)
        {
            cs.Append("User Id=").Append(Quote(user)).Append(";");
            cs.Append("Password=").Append(Quote(Str(req, "password"))).Append(";");
        }
        Stopwatch sw = Stopwatch.StartNew();
        c.ConnectionString = cs.ToString();
        c.Open();
        Conn = c;
        lock (CatRequests) { ConnString = cs.ToString(); }
        Dictionary<string, object> r = Ev("opened");
        r["version"] = c.ServerVersion;
        r["ms"] = sw.ElapsedMilliseconds;
        Send(r);
    }

    // Valore tra virgolette doppie (le virgolette interne raddoppiate): password con caratteri speciali.
    static string Quote(string v)
    {
        // Oracle non ammette " nelle password: in quel caso apici singoli (li accetta il parser di ODP.NET).
        return v.Contains("\"") ? "'" + v + "'" : "\"" + v + "\"";
    }

    static void NeedConn()
    {
        if (Conn == null)
            throw new InvalidOperationException("connessione non aperta");
    }

    static void ClosePark()
    {
        Pending = null;
        ParkedKinds = null;
        if (Parked != null)
        {
            try { Parked.Dispose(); } catch { }
            Parked = null;
        }
        if (ParkedCmd != null)
        {
            try { ParkedCmd.Dispose(); } catch { }
            ParkedCmd = null;
        }
    }

    // Oracle non vuole il ";" finale nelle istruzioni SQL, ma un blocco PL/SQL sì.
    static string Statement(string sql)
    {
        string s = sql.Trim();
        if (!s.EndsWith(";"))
            return s;
        string u = s.ToUpperInvariant();
        bool plsql = u.StartsWith("BEGIN") || u.StartsWith("DECLARE") || u.EndsWith("END;")
            || System.Text.RegularExpressions.Regex.IsMatch(u, @"^CREATE\s+(OR\s+REPLACE\s+)?(EDITIONABLE\s+|NONEDITIONABLE\s+)?(PROCEDURE|FUNCTION|PACKAGE|TRIGGER|TYPE)\b");
        return plsql ? s : s.TrimEnd(';').TrimEnd();
    }

    // ---------- proprietà di ODP.NET per riflessione ----------

    static PropertyInfo Prop(object o, string name)
    {
        return o.GetType().GetProperty(name, BindingFlags.Public | BindingFlags.Instance);
    }

    static void SetProp(object o, string name, long value)
    {
        try
        {
            PropertyInfo p = Prop(o, name);
            if (p != null && p.CanWrite)
                p.SetValue(o, Convert.ChangeType(value, p.PropertyType, System.Globalization.CultureInfo.InvariantCulture), null);
        }
        catch { }
    }

    static long GetLong(object o, string name)
    {
        try
        {
            PropertyInfo p = Prop(o, name);
            return p == null ? 0 : Convert.ToInt64(p.GetValue(o, null), System.Globalization.CultureInfo.InvariantCulture);
        }
        catch { return 0; }
    }

    // Lettura veloce: ODP.NET chiede al server FetchSize byte per giro (128 KB se non detto). Con
    // righe larghe (molte VARCHAR2(4000)) ne arrivano poche per giro, a volte una: mille righe =
    // mille giri di rete. Qui il giro si dimensiona sulla riga (RowSize) per avere tutto il limite
    // in pochi giri, entro MaxFetchBytes.
    static void TuneFetch(DbCommand cmd, DbDataReader rd, int limit)
    {
        long row = GetLong(cmd, "RowSize");
        if (row <= 0)
            return;
        long want = row * Math.Min((long)limit + 1, 100000L);
        long size = Math.Max(Math.Min(want, MaxFetchBytes), Math.Max(row, MinFetchBytes));
        SetProp(rd, "FetchSize", size);
    }

    static void Run(Dictionary<string, object> req)
    {
        NeedConn();
        ClosePark();
        int limit = Int(req, "limit", 1000);
        int maxCell = Int(req, "maxCell", 4096);
        int timeout = Int(req, "timeout", 0);
        bool canPark = Bool(req, "canPark");
        DbCommand cmd = Conn.CreateCommand();
        cmd.CommandText = Statement(Str(req, "sql"));
        if (timeout > 0)
            cmd.CommandTimeout = timeout;
        // CLOB e LONG arrivano con la riga (niente giro di rete per ogni cella): i CLOB fino a
        // maxCell caratteri (oltre si tronca comunque), i LONG interi (senza ROWID nella SELECT
        // non si potrebbero leggere a pezzi).
        SetProp(cmd, "InitialLOBFetchSize", Math.Min((long)maxCell + 1, 32767));
        SetProp(cmd, "InitialLONGFetchSize", -1);
        SetProp(cmd, "FetchSize", 1L << 20);
        DbDataReader rd;
        Stopwatch sw = Stopwatch.StartNew();
        lock (CmdLock) { Running = cmd; }
        try
        {
            rd = cmd.ExecuteReader();
        }
        catch
        {
            lock (CmdLock) { Running = null; }
            cmd.Dispose();
            throw;
        }
        long execMs = sw.ElapsedMilliseconds;
        bool keep = false;
        try
        {
            if (rd.FieldCount == 0)
            {
                Dictionary<string, object> end = Ev("end");
                end["rows"] = -1;
                end["truncated"] = false;
                end["more"] = false;
                end["affected"] = rd.RecordsAffected;
                end["execMs"] = execMs;
                end["fetchMs"] = 0;
                Send(end);
                return;
            }
            TuneFetch(cmd, rd, limit);
            List<object> cols = new List<object>();
            int[] kinds = new int[rd.FieldCount];
            for (int i = 0; i < rd.FieldCount; i++)
            {
                Dictionary<string, object> c = new Dictionary<string, object>();
                c["name"] = rd.GetName(i);
                string dt = rd.GetDataTypeName(i);
                c["type"] = dt;
                Type ft = rd.GetFieldType(i);
                c["net"] = ft == null ? "" : ft.Name;
                kinds[i] = KindOf(ft, dt);
                cols.Add(c);
            }
            Dictionary<string, object> ce = Ev("columns");
            ce["cols"] = cols;
            Send(ce);
            long t1 = sw.ElapsedMilliseconds;
            bool more = Pump(rd, kinds, limit, maxCell);
            keep = more && canPark && !Cancelled;
            Dictionary<string, object> e2 = Ev("end");
            e2["truncated"] = more;
            e2["more"] = keep;
            e2["affected"] = -1;
            e2["rows"] = LastCount;
            e2["execMs"] = execMs;
            e2["fetchMs"] = sw.ElapsedMilliseconds - t1;
            Send(e2);
            if (keep)
            {
                Parked = rd;
                ParkedCmd = cmd;
                ParkedKinds = kinds;
            }
        }
        finally
        {
            lock (CmdLock) { Running = null; }
            if (!keep)
            {
                try { rd.Dispose(); } catch { }
                cmd.Dispose();
            }
        }
    }

    static void More(Dictionary<string, object> req)
    {
        if (Parked == null)
            throw new InvalidOperationException("il risultato non è più aperto: riesegui la query");
        int limit = Int(req, "limit", 1000);
        int maxCell = Int(req, "maxCell", 4096);
        lock (CmdLock) { Running = ParkedCmd; }
        bool more;
        Stopwatch sw = Stopwatch.StartNew();
        try
        {
            more = Pump(Parked, ParkedKinds, limit, maxCell);
        }
        catch
        {
            ClosePark();
            throw;
        }
        finally
        {
            lock (CmdLock) { Running = null; }
        }
        bool keep = more && !Cancelled;
        Dictionary<string, object> e = Ev("end");
        e["truncated"] = more;
        e["more"] = keep;
        e["affected"] = -1;
        e["rows"] = LastCount;
        e["execMs"] = 0;
        e["fetchMs"] = sw.ElapsedMilliseconds;
        Send(e);
        if (!keep)
            ClosePark();
    }

    static int LastCount;

    // Fino a `limit` righe a blocchi; true se ce ne sono altre (la riga in più resta da leggere:
    // si guarda con Read() solo dopo il limite, e il cursore di Oracle non torna indietro, quindi
    // la riga letta per controllare si tiene da parte).
    static object[] Pending;

    static bool Pump(DbDataReader rd, int[] kinds, int limit, int maxCell)
    {
        int n = 0;
        List<object> batch = new List<object>();
        if (Pending != null && rd == Parked)
        {
            batch.Add(Pending);
            Pending = null;
            n++;
        }
        else
        {
            Pending = null;
        }
        while (n < limit && !Cancelled && rd.Read())
        {
            batch.Add(RowOf(rd, kinds, maxCell));
            n++;
            if (batch.Count >= Batch)
            {
                SendRows(batch);
                batch = new List<object>();
            }
        }
        if (batch.Count > 0)
            SendRows(batch);
        LastCount = n;
        if (Cancelled || n < limit)
            return false;
        if (rd.Read())
        {
            Pending = RowOf(rd, kinds, maxCell);
            return true;
        }
        return false;
    }

    static void SendRows(List<object> rows)
    {
        Dictionary<string, object> e = Ev("rows");
        e["rows"] = rows;
        Send(e);
    }

    // Come leggere una colonna (calcolato una volta per risultato, non per cella).
    const int KText = 0, KDecimal = 1, KDouble = 2, KSingle = 3, KDate = 4, KBytes = 5, KClob = 6;

    static int KindOf(Type t, string dataType)
    {
        string dt = (dataType ?? "").ToUpperInvariant();
        if (dt == "CLOB" || dt == "NCLOB")
            return KClob;
        if (t == typeof(decimal)) return KDecimal;
        if (t == typeof(double)) return KDouble;
        if (t == typeof(float)) return KSingle;
        if (t == typeof(DateTime)) return KDate;
        if (t == typeof(byte[])) return KBytes;
        return KText;
    }

    static object[] RowOf(DbDataReader rd, int[] kinds, int maxCell)
    {
        object[] row = new object[kinds.Length];
        for (int i = 0; i < row.Length; i++)
            row[i] = Cell(rd, i, kinds[i], maxCell);
        return row;
    }

    static string Cell(DbDataReader rd, int i, int kind, int maxCell)
    {
        if (rd.IsDBNull(i))
            return null;
        System.Globalization.CultureInfo inv = System.Globalization.CultureInfo.InvariantCulture;
        string s;
        try
        {
            switch (kind)
            {
                case KDecimal:
                    {
                        // decimal di .NET: 28-29 cifre. Oltre (o per valori minuscoli che
                        // diventerebbero 0) il valore di Oracle (OracleDecimal) con tutte le cifre.
                        decimal d = rd.GetDecimal(i);
                        s = d == 0m ? Convert.ToString(rd.GetProviderSpecificValue(i), inv) : d.ToString(inv);
                        break;
                    }
                case KDouble:
                    s = rd.GetDouble(i).ToString("R", inv);
                    break;
                case KSingle:
                    s = rd.GetFloat(i).ToString("R", inv);
                    break;
                case KDate:
                    {
                        DateTime d = rd.GetDateTime(i);
                        s = d.ToString(d.Ticks % TimeSpan.TicksPerSecond == 0 ? "yyyy-MM-dd HH:mm:ss" : "yyyy-MM-dd HH:mm:ss.FFFFFFF", inv);
                        break;
                    }
                case KBytes:
                    {
                        long len = rd.GetBytes(i, 0, null, 0, 0);
                        int take = (int)Math.Min(len, Math.Max(1, maxCell / 2));
                        byte[] b = new byte[take];
                        rd.GetBytes(i, 0, b, 0, take);
                        StringBuilder sb = new StringBuilder(2 + take * 2);
                        sb.Append("0x");
                        foreach (byte x in b)
                            sb.Append(x.ToString("X2"));
                        if (len > take)
                            sb.Append("…");
                        return sb.ToString();
                    }
                case KClob:
                    {
                        // Solo i primi maxCell caratteri (arrivati con la riga): niente lettura
                        // dell'intero CLOB.
                        char[] buf = new char[maxCell + 1];
                        long got = rd.GetChars(i, 0, buf, 0, buf.Length);
                        if (got > maxCell)
                            return new string(buf, 0, maxCell) + "…";
                        return new string(buf, 0, (int)got);
                    }
                default:
                    s = Convert.ToString(rd.GetValue(i), inv);
                    break;
            }
        }
        catch
        {
            try { s = Convert.ToString(rd.GetValue(i), inv); }
            catch { s = Convert.ToString(rd.GetProviderSpecificValue(i), inv); }
        }
        if (s != null && s.Length > maxCell)
            s = s.Substring(0, maxCell) + "…";
        return s;
    }

    // ---------- catalogo (seconda connessione, thread a parte) ----------

    static void CatalogLoop()
    {
        while (true)
        {
            Dictionary<string, object> req;
            string cs;
            lock (CatRequests)
            {
                while (CatRequests.Count == 0)
                    Monitor.Wait(CatRequests);
                req = CatRequests.Dequeue();
                cs = ConnString;
            }
            string op = Str(req, "op");
            try
            {
                long openMs = 0;
                if (CatConn == null)
                {
                    if (cs == null)
                        throw new InvalidOperationException("connessione non aperta");
                    Stopwatch so = Stopwatch.StartNew();
                    DbConnection c = (DbConnection)Activator.CreateInstance(ConnType);
                    c.ConnectionString = cs;
                    c.Open();
                    lock (CatRequests) { CatConn = c; }
                    openMs = so.ElapsedMilliseconds;
                }
                if (op == "catalog")
                    Catalog(req, openMs);
                else
                    SchemaColumns(req);
            }
            catch (Exception e)
            {
                Dictionary<string, object> r = Err(Message(e));
                r["tag"] = "cat";
                r["op"] = op;
                r["schema"] = Str(req, "schema");
                Send(r);
            }
        }
    }

    // Schemi di Oracle stesso, esclusi dal catalogo (oltre a ORACLE_MAINTAINED dalla 12c).
    static readonly string[] SystemOwners = {
        "SYS", "SYSTEM", "XDB", "MDSYS", "CTXSYS", "ORDSYS", "ORDDATA", "ORDPLUGINS", "OLAPSYS", "WMSYS", "EXFSYS",
        "DBSNMP", "APPQOSSYS", "OUTLN", "LBACSYS", "DVSYS", "DVF", "AUDSYS", "GSMADMIN_INTERNAL", "OJVMSYS",
        "SI_INFORMTN_SCHEMA", "ANONYMOUS", "MDDATA", "SYSMAN", "OWBSYS", "OWBSYS_AUDIT", "DIP", "ORACLE_OCM",
        "XS$NULL", "SPATIAL_CSW_ADMIN_USR", "SPATIAL_WFS_ADMIN_USR", "DBSFWUSER", "REMOTE_SCHEDULER_AGENT",
        "GGSYS", "GSMCATUSER", "GSMUSER", "SYSBACKUP", "SYSDG", "SYSKM", "SYSRAC", "PUBLIC", "FLOWS_FILES",
        "APEX_PUBLIC_USER", "MGMT_VIEW", "SCOTT_OLD", "TSMSYS", "OLAPSYS", "CSMIG", "PERFSTAT"
    };

    static string OwnerFilter(bool maintained)
    {
        StringBuilder sb = new StringBuilder("owner NOT IN (");
        for (int i = 0; i < SystemOwners.Length; i++)
        {
            if (i > 0) sb.Append(",");
            sb.Append(Lit(SystemOwners[i]));
        }
        sb.Append(") AND owner NOT LIKE 'APEX\\_%' ESCAPE '\\' AND owner NOT LIKE 'FLOWS\\_%' ESCAPE '\\'");
        if (maintained)
            sb.Append(" AND owner NOT IN (SELECT username FROM all_users WHERE oracle_maintained = 'Y')");
        return sb.ToString();
    }

    // Letterale SQL tra apici (apici interni raddoppiati).
    static string Lit(string v)
    {
        return "'" + v.Replace("'", "''") + "'";
    }

    static List<object[]> Query(DbConnection conn, string sql, int max, out bool truncated)
    {
        List<object[]> rows = new List<object[]>();
        truncated = false;
        using (DbCommand cmd = conn.CreateCommand())
        {
            cmd.CommandText = sql;
            SetProp(cmd, "FetchSize", 4L << 20);
            using (DbDataReader rd = cmd.ExecuteReader())
            {
                while (rd.Read())
                {
                    if (rows.Count >= max)
                    {
                        truncated = true;
                        break;
                    }
                    object[] r = new object[rd.FieldCount];
                    for (int i = 0; i < r.Length; i++)
                        r[i] = rd.IsDBNull(i) ? null : Convert.ToString(rd.GetValue(i), System.Globalization.CultureInfo.InvariantCulture);
                    rows.Add(r);
                }
            }
        }
        return rows;
    }

    const string ColumnFields = "table_name, column_name, data_type, data_length, data_precision, data_scale, char_length";

    // Colonne di uno schema: dalla vista USER_ (veloce, senza controlli dei privilegi) se è lo
    // schema dell'utente, altrimenti da ALL_TAB_COLUMNS filtrata per proprietario.
    static List<object[]> ColumnsOf(DbConnection conn, string schema, string sessionUser, int max, out bool truncated)
    {
        string sql = schema == sessionUser
            ? "SELECT " + Lit(schema) + ", " + ColumnFields + " FROM user_tab_columns ORDER BY table_name, column_id"
            : "SELECT owner, " + ColumnFields + " FROM all_tab_columns WHERE owner = " + Lit(schema) + " ORDER BY table_name, column_id";
        return Query(conn, sql, max, out truncated);
    }

    static void Catalog(Dictionary<string, object> req, long openMs)
    {
        Stopwatch sw = Stopwatch.StartNew();
        int maxTables = Int(req, "maxTables", 20000);
        int maxColumns = Int(req, "maxColumns", 200000);
        bool t1, t0, t2 = false;
        string schema = "", user = "";
        List<object[]> s = Query(CatConn, "SELECT SYS_CONTEXT('USERENV','CURRENT_SCHEMA'), SYS_CONTEXT('USERENV','SESSION_USER') FROM DUAL", 1, out t0);
        if (s.Count > 0)
        {
            schema = (string)s[0][0] ?? "";
            user = (string)s[0][1] ?? "";
        }
        List<object[]> tables;
        string tsql = "SELECT owner, table_name, 'TABLE' FROM all_tables WHERE {0} AND nested = 'NO' AND secondary = 'N' "
            + "UNION ALL SELECT owner, view_name, 'VIEW' FROM all_views WHERE {0}";
        try
        {
            tables = Query(CatConn, string.Format(tsql, OwnerFilter(true)), maxTables, out t1);
        }
        catch
        {
            // Prima della 12c non c'è ORACLE_MAINTAINED.
            tables = Query(CatConn, string.Format(tsql, OwnerFilter(false)), maxTables, out t1);
        }
        List<object[]> columns = schema.Length > 0 ? ColumnsOf(CatConn, schema, user, maxColumns, out t2) : new List<object[]>();
        List<object> cols = new List<object>(columns.Count);
        foreach (object[] c in columns)
            cols.Add(new object[] { c[0], c[1], c[2], TypeLabel(c) });
        Dictionary<string, object> e = Ev("catalog");
        e["tag"] = "cat";
        e["defaultSchema"] = schema;
        e["tables"] = tables;
        e["columns"] = cols;
        e["truncated"] = t1 || t2;
        e["openMs"] = openMs;
        e["ms"] = sw.ElapsedMilliseconds;
        Send(e);
    }

    static void SchemaColumns(Dictionary<string, object> req)
    {
        Stopwatch sw = Stopwatch.StartNew();
        string schema = Str(req, "schema");
        int maxColumns = Int(req, "maxColumns", 200000);
        bool t0, t1;
        string user = "";
        List<object[]> s = Query(CatConn, "SELECT SYS_CONTEXT('USERENV','SESSION_USER') FROM DUAL", 1, out t0);
        if (s.Count > 0)
            user = (string)s[0][0] ?? "";
        List<object[]> columns = ColumnsOf(CatConn, schema, user, maxColumns, out t1);
        List<object> cols = new List<object>(columns.Count);
        foreach (object[] c in columns)
            cols.Add(new object[] { c[1], c[2], TypeLabel(c) });
        Dictionary<string, object> e = Ev("schemaColumns");
        e["tag"] = "cat";
        e["schema"] = schema;
        e["columns"] = cols;
        e["truncated"] = t1;
        e["ms"] = sw.ElapsedMilliseconds;
        Send(e);
    }

    // Tipo come lo si scrive: VARCHAR2(50), NUMBER(12,2), DATE.
    static string TypeLabel(object[] c)
    {
        string type = (string)c[3] ?? "";
        string len = (string)c[4], prec = (string)c[5], scale = (string)c[6], chars = (string)c[7];
        if (type.Contains("CHAR"))
            return type + "(" + (chars != null && chars != "0" ? chars : len) + ")";
        if (type == "RAW")
            return type + "(" + len + ")";
        if (type == "NUMBER" && prec != null)
            return scale != null && scale != "0" ? "NUMBER(" + prec + "," + scale + ")" : "NUMBER(" + prec + ")";
        return type;
    }

    // ---------- JSON ----------

    static Dictionary<string, object> Ev(string name)
    {
        Dictionary<string, object> d = new Dictionary<string, object>();
        d["ev"] = name;
        return d;
    }

    static Dictionary<string, object> Err(string message)
    {
        Dictionary<string, object> d = Ev("error");
        d["message"] = message;
        return d;
    }

    static string Message(Exception e)
    {
        while (e is TargetInvocationException && e.InnerException != null)
            e = e.InnerException;
        return e.Message;
    }

    static void Send(Dictionary<string, object> ev)
    {
        string line = Json.Serialize(ev);
        lock (OutLock)
        {
            Out.WriteLine(line);
            Out.Flush();
        }
    }

    static string Str(Dictionary<string, object> d, string k)
    {
        object v;
        return d.TryGetValue(k, out v) && v != null ? Convert.ToString(v, System.Globalization.CultureInfo.InvariantCulture) : "";
    }

    static int Int(Dictionary<string, object> d, string k, int def)
    {
        object v;
        if (!d.TryGetValue(k, out v) || v == null)
            return def;
        try { return Convert.ToInt32(v, System.Globalization.CultureInfo.InvariantCulture); }
        catch { return def; }
    }

    static bool Bool(Dictionary<string, object> d, string k)
    {
        object v;
        return d.TryGetValue(k, out v) && v is bool && (bool)v;
    }
}
