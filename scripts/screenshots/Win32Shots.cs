// Helper Win32 per scripts/screenshots.ps1 (Add-Type, C# 5 di Windows PowerShell 5.1):
// trova la finestra di spritzer per PID, la mette in fondo alle altre a dimensione fissa, le manda
// tasti e click come messaggi (tastiera, mouse e fuoco veri restano a chi usa il PC) e la cattura
// con PrintWindow.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class Win32Shots
{
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }

    delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);

    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder sb, int n);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out RECT r);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out RECT r);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr hwnd, ref POINT p);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr hwnd, int cmd);
    [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool AttachThreadInput(uint a, uint b, bool attach);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] static extern bool GetKeyboardState(byte[] keys);
    [DllImport("user32.dll")] static extern bool SetKeyboardState(byte[] keys);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp, uint flags, uint timeout, out IntPtr result);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr hwnd, int attr, out RECT r, int size);

    const uint WM_ACTIVATE = 0x06, WM_SETFOCUS = 0x07, WM_NCACTIVATE = 0x86, WM_KEYDOWN = 0x100, WM_KEYUP = 0x101, WM_CHAR = 0x102;
    const uint WM_MOUSEMOVE = 0x200, WM_LBUTTONDOWN = 0x201, WM_LBUTTONUP = 0x202;
    const int DWMWA_EXTENDED_FRAME_BOUNDS = 9;
    const uint SWP_NOSIZE = 1, SWP_NOMOVE = 2, SWP_NOZORDER = 4, SWP_NOACTIVATE = 0x10;
    const uint PW_RENDERFULLCONTENT = 2;

    /// Coordinate fisiche anche per questo processo (PowerShell non e' DPI-aware).
    public static void DpiAware()
    {
        try { SetProcessDpiAwarenessContext(new IntPtr(-4)); } catch { }
    }

    /// Finestra principale visibile di classe `cls` del processo `pid` (Zero se non c'e').
    public static IntPtr FindByPid(int pid, string cls)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows(delegate (IntPtr h, IntPtr l)
        {
            uint p;
            GetWindowThreadProcessId(h, out p);
            if (p != (uint)pid || !IsWindowVisible(h)) return true;
            StringBuilder sb = new StringBuilder(256);
            GetClassName(h, sb, sb.Capacity);
            if (sb.ToString() != cls) return true;
            found = h;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static int ProcessOf(IntPtr h)
    {
        uint p;
        GetWindowThreadProcessId(h, out p);
        return (int)p;
    }

    public static uint Dpi(IntPtr h)
    {
        uint d = GetDpiForWindow(h);
        return d == 0 ? 96 : d;
    }

    /// Rettangolo visibile della finestra (senza i bordi invisibili di ridimensionamento).
    public static RECT Frame(IntPtr h)
    {
        RECT r;
        if (DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, out r, Marshal.SizeOf(typeof(RECT))) != 0)
            GetWindowRect(h, out r);
        return r;
    }

    /// Porta il rettangolo visibile a `w`x`h` pixel fisici con l'angolo in (x, y).
    public static void Place(IntPtr h, int x, int y, int w, int hgt)
    {
        if (IsZoomed(h) || IsIconic(h)) ShowWindow(h, 9); // SW_RESTORE
        SetWindowPos(h, IntPtr.Zero, x, y, w, hgt, SWP_NOZORDER | SWP_NOACTIVATE);
        for (int i = 0; i < 2; i++)
        {
            RECT win, vis;
            GetWindowRect(h, out win);
            vis = Frame(h);
            int l = vis.Left - win.Left, t = vis.Top - win.Top, r = win.Right - vis.Right, b = win.Bottom - vis.Bottom;
            SetWindowPos(h, IntPtr.Zero, x - l, y - t, w + l + r, hgt + t + b, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    /// Finestra attiva adesso, da passare a `Hide`.
    public static IntPtr Foreground() { return GetForegroundWindow(); }

    /// Mette la finestra in fondo alle altre, ridando il fuoco a `previous` se l'ha preso.
    public static void Hide(IntPtr h, IntPtr previous)
    {
        SetWindowPos(h, new IntPtr(1), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE);
        if (GetForegroundWindow() == h && previous != IntPtr.Zero) SetForegroundWindow(previous);
        Focus(h);
    }

    /// Dice alla finestra di avere il fuoco: si disegna come quella in uso.
    public static void Focus(IntPtr h)
    {
        PostMessage(h, WM_ACTIVATE, new IntPtr(1), IntPtr.Zero);
        PostMessage(h, WM_SETFOCUS, IntPtr.Zero, IntPtr.Zero);
        PostMessage(h, WM_NCACTIVATE, new IntPtr(1), IntPtr.Zero);
    }

    static void Press(IntPtr h, ushort vk)
    {
        PostMessage(h, WM_KEYDOWN, new IntPtr(vk), new IntPtr(1));
        PostMessage(h, WM_KEYUP, new IntPtr(vk), new IntPtr(unchecked((int)0xC0000001)));
    }

    static IntPtr At(int x, int y) { return new IntPtr((y << 16) | (x & 0xFFFF)); }

    /// Accordo: modificatori (VK) premuti mentre si preme `vk`, solo per il thread della finestra.
    public static void Chord(IntPtr h, ushort[] mods, ushort vk)
    {
        if (mods.Length == 0) { Press(h, vk); return; }
        uint pid, thread = GetWindowThreadProcessId(h, out pid), me = GetCurrentThreadId();
        if (!AttachThreadInput(me, thread, true)) throw new InvalidOperationException("tasti non mandati alla finestra di spritzer");
        try
        {
            byte[] before = new byte[256], keys = new byte[256];
            GetKeyboardState(before);
            before.CopyTo(keys, 0);
            foreach (ushort m in mods) keys[m] = 0x80;
            SetKeyboardState(keys);
            Press(h, vk);
            Ping(h, 2000);
            Thread.Sleep(100);
            SetKeyboardState(before);
        }
        finally { AttachThreadInput(me, thread, false); }
    }

    /// Testo come caratteri Unicode (WM_CHAR), un carattere alla volta.
    public static void Type(IntPtr h, string text, int delayMs)
    {
        foreach (char c in text)
        {
            PostMessage(h, WM_CHAR, new IntPtr(c), new IntPtr(1));
            if (delayMs > 0) Thread.Sleep(delayMs);
        }
    }

    /// Click sinistro nel punto (x, y) dell'area client, in pixel fisici.
    public static void Click(IntPtr h, int x, int y)
    {
        MoveMouse(h, x, y);
        Thread.Sleep(60);
        PostMessage(h, WM_LBUTTONDOWN, new IntPtr(1), At(x, y));
        PostMessage(h, WM_LBUTTONUP, IntPtr.Zero, At(x, y));
    }

    /// Trascina con il tasto sinistro dal punto (x1, y1) al punto (x2, y2) dell'area client, in pixel
    /// fisici, senza rilasciare.
    public static void Drag(IntPtr h, int x1, int y1, int x2, int y2)
    {
        MoveMouse(h, x1, y1);
        PostMessage(h, WM_LBUTTONDOWN, new IntPtr(1), At(x1, y1));
        for (int i = 1; i <= 12; i++)
        {
            Thread.Sleep(15);
            PostMessage(h, WM_MOUSEMOVE, new IntPtr(1), At(x1 + (x2 - x1) * i / 12, y1 + (y2 - y1) * i / 12));
        }
    }

    /// Sposta il mouse della finestra nel punto (x, y) dell'area client (anche per togliere hover e
    /// tooltip).
    public static void MoveMouse(IntPtr h, int x, int y) { PostMessage(h, WM_MOUSEMOVE, IntPtr.Zero, At(x, y)); }

    /// Origine dell'area client rispetto al rettangolo visibile della finestra.
    public static POINT ClientOffset(IntPtr h)
    {
        POINT p = new POINT();
        ClientToScreen(h, ref p);
        RECT f = Frame(h);
        p.X -= f.Left; p.Y -= f.Top;
        return p;
    }

    public static RECT Client(IntPtr h)
    {
        RECT r;
        GetClientRect(h, out r);
        return r;
    }

    /// Aspetta che la finestra elabori i messaggi in coda (fino a `ms`).
    public static bool Ping(IntPtr h, uint ms)
    {
        IntPtr res;
        return SendMessageTimeout(h, 0, IntPtr.Zero, IntPtr.Zero, 2 /* SMTO_ABORTIFHUNG */, ms, out res) != IntPtr.Zero;
    }

    /// Cattura il rettangolo visibile della finestra con PrintWindow (contenuto Direct2D e WebView2
    /// compresi), anche se un'altra finestra la copre.
    public static Bitmap Capture(IntPtr h)
    {
        RECT win;
        GetWindowRect(h, out win);
        RECT vis = Frame(h);
        int w = win.Right - win.Left, hh = win.Bottom - win.Top;
        using (Bitmap full = new Bitmap(w, hh, PixelFormat.Format32bppArgb))
        {
            using (Graphics g = Graphics.FromImage(full))
            {
                IntPtr dc = g.GetHdc();
                try { PrintWindow(h, dc, PW_RENDERFULLCONTENT); }
                finally { g.ReleaseHdc(dc); }
            }
            Rectangle crop = new Rectangle(vis.Left - win.Left, vis.Top - win.Top, vis.Right - vis.Left, vis.Bottom - vis.Top);
            Bitmap outBmp = new Bitmap(crop.Width, crop.Height, PixelFormat.Format24bppRgb);
            using (Graphics g2 = Graphics.FromImage(outBmp))
            {
                g2.DrawImage(full, new Rectangle(0, 0, crop.Width, crop.Height), crop, GraphicsUnit.Pixel);
            }
            return outBmp;
        }
    }

    /// Frazione di pixel diversi fra due catture della stessa finestra (campionati ogni 4 px).
    public static double ChangedFraction(Bitmap a, Bitmap b)
    {
        if (a.Width != b.Width || a.Height != b.Height) return 1;
        int changed = 0, n = 0;
        for (int y = 0; y < a.Height; y += 4)
            for (int x = 0; x < a.Width; x += 4)
            {
                n++;
                Color p = a.GetPixel(x, y), q = b.GetPixel(x, y);
                if (Math.Abs(p.R - q.R) + Math.Abs(p.G - q.G) + Math.Abs(p.B - q.B) > 24) changed++;
            }
        return n == 0 ? 0 : (double)changed / n;
    }

    /// Doppio Shift, entro la finestra di 300 ms.
    public static void DoubleShift(IntPtr h)
    {
        Press(h, 0x10);
        Thread.Sleep(100);
        Press(h, 0x10);
    }

    /// Rettangolo dei pixel di colore `rgb` (scarto `tolerance` per canale) dalla riga `minY` in giu';
    /// vuoto se non ce ne sono. Serve a trovare un elemento dal suo colore, senza coordinate fisse.
    public static Rectangle FindColor(Bitmap b, int rgb, int tolerance, int minY)
    {
        Color want = Color.FromArgb(rgb);
        int left = int.MaxValue, top = int.MaxValue, right = -1, bottom = -1;
        for (int y = Math.Max(0, minY); y < b.Height; y++)
            for (int x = 0; x < b.Width; x++)
            {
                Color c = b.GetPixel(x, y);
                if (Math.Abs(c.R - want.R) > tolerance || Math.Abs(c.G - want.G) > tolerance || Math.Abs(c.B - want.B) > tolerance) continue;
                left = Math.Min(left, x); top = Math.Min(top, y);
                right = Math.Max(right, x); bottom = Math.Max(bottom, y);
            }
        return right < 0 ? Rectangle.Empty : new Rectangle(left, top, right - left + 1, bottom - top + 1);
    }

    /// Frazione di pixel quasi neri (cattura vuota o finestra non ancora disegnata).
    public static double DarkFraction(Bitmap b)
    {
        int dark = 0, n = 0;
        for (int y = 0; y < b.Height; y += 7)
            for (int x = 0; x < b.Width; x += 7)
            {
                Color c = b.GetPixel(x, y);
                n++;
                if (c.R < 6 && c.G < 6 && c.B < 6) dark++;
            }
        return n == 0 ? 1 : (double)dark / n;
    }
}

// Server HTTP minimo su 127.0.0.1 per le scene `api` e `browser`: risponde con i file di una
// cartella (index.html per "/") e con le risposte JSON indicate per percorso. Niente rete esterna.
public class DemoServer
{
    readonly System.Net.Sockets.TcpListener listener;
    readonly System.Net.Sockets.TcpListener listener6;
    readonly string root;
    readonly Dictionary<string, string> json = new Dictionary<string, string>();
    public int Port { get; private set; }

    public DemoServer(string root, int port)
    {
        this.root = root;
        listener = new System.Net.Sockets.TcpListener(System.Net.IPAddress.Loopback, port);
        listener.Start();
        Port = ((System.Net.IPEndPoint)listener.LocalEndpoint).Port;
        Start(listener);
        // Anche ::1: `localhost` prova prima IPv6 e senza risposta aspetta ~2 s prima di IPv4.
        try
        {
            listener6 = new System.Net.Sockets.TcpListener(System.Net.IPAddress.IPv6Loopback, Port);
            listener6.Start();
            Start(listener6);
        }
        catch { listener6 = null; }
    }

    void Start(System.Net.Sockets.TcpListener l)
    {
        Thread t = new Thread(delegate () { Loop(l); });
        t.IsBackground = true;
        t.Start();
    }

    public void Json(string path, string body) { json[path] = body; }

    public void Stop()
    {
        try { listener.Stop(); } catch { }
        try { if (listener6 != null) listener6.Stop(); } catch { }
    }

    void Loop(System.Net.Sockets.TcpListener l)
    {
        while (true)
        {
            System.Net.Sockets.TcpClient c;
            try { c = l.AcceptTcpClient(); } catch { return; }
            ThreadPool.QueueUserWorkItem(delegate { Serve(c); });
        }
    }

    void Serve(System.Net.Sockets.TcpClient c)
    {
        try
        {
            using (c)
            {
                System.IO.Stream s = c.GetStream();
                System.IO.StreamReader r = new System.IO.StreamReader(s, Encoding.ASCII);
                string first = r.ReadLine();
                if (first == null) return;
                string line;
                int length = 0;
                while (!string.IsNullOrEmpty(line = r.ReadLine()))
                    if (line.StartsWith("Content-Length:", StringComparison.OrdinalIgnoreCase))
                        int.TryParse(line.Substring(15).Trim(), out length);
                if (length > 0) { char[] buf = new char[length]; r.ReadBlock(buf, 0, length); }
                string[] parts = first.Split(' ');
                string path = parts.Length > 1 ? parts[1] : "/";
                int q = path.IndexOf('?');
                string bare = q >= 0 ? path.Substring(0, q) : path;
                byte[] body;
                string type;
                int status = 200;
                if (json.ContainsKey(bare)) { body = Encoding.UTF8.GetBytes(json[bare]); type = "application/json; charset=utf-8"; }
                else
                {
                    string rel = bare == "/" ? "index.html" : bare.TrimStart('/').Replace('/', '\\');
                    string file = System.IO.Path.Combine(root, rel);
                    if (!rel.Contains("..") && System.IO.File.Exists(file))
                    {
                        body = System.IO.File.ReadAllBytes(file);
                        type = file.EndsWith(".html") ? "text/html; charset=utf-8" : "application/octet-stream";
                    }
                    else { status = 404; body = Encoding.UTF8.GetBytes("{\"error\":\"not found\"}"); type = "application/json"; }
                }
                string head = "HTTP/1.1 " + status + (status == 200 ? " OK" : " Not Found") + "\r\nContent-Type: " + type +
                    "\r\nContent-Length: " + body.Length + "\r\nServer: acme-shop-dev\r\nX-Request-Id: 7f3c2a91\r\nConnection: close\r\n\r\n";
                byte[] h = Encoding.ASCII.GetBytes(head);
                s.Write(h, 0, h.Length);
                s.Write(body, 0, body.Length);
            }
        }
        catch { }
    }
}
