// Pagina host delle sandbox Linux di spritzer (src/boundary/platform/win32/sandbox/mod.rs).
//
// Gira in un WebView2 nascosto. Tiene un kernel unkernel per pane, ognuno in un Web Worker, e fa
// da ponte con l'app:
//   app → pagina (PostWebMessageAsJson): start, in, resize, kill
//   pagina → app (chrome.webview.postMessage, stringa JSON): ready, out, exit, err
// I byte del terminale viaggiano in base64. La cartella del pane è montata su /work con un file
// system le cui richieste (/fs/<id>/...) le serve l'app (sola lettura o modificabile).
import * as unk from "./dist/web.mjs";

const vms = new Map();
// Pane il cui kernel sta partendo: ultima dimensione e input arrivati nel frattempo, applicati
// appena il kernel c'è (spritzer ridimensiona il pane subito dopo averlo creato).
const booting = new Map();
const post = (m) => window.chrome.webview.postMessage(JSON.stringify(m));

function toB64(u8) {
  let s = "";
  for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode.apply(null, u8.subarray(i, i + 0x8000));
  return btoa(s);
}

function fromB64(s) {
  const b = atob(s);
  const u = new Uint8Array(b.length);
  for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i);
  return u;
}

// File system sulla cartella montata su /work: ogni operazione è una richiesta all'app (fs.rs),
// che risponde con un codice errno nel corpo quando fallisce.
const ERRNO = /^E[A-Z]+$/;
class HostFs {
  constructor(id) {
    this.base = `/fs/${id}/`;
  }
  async req(op, path, extra = "", body) {
    const url = `${this.base}${op}?p=${encodeURIComponent(path)}${extra}`;
    const r = await fetch(url, body === undefined ? undefined : { method: "POST", body });
    if (!r.ok) {
      const code = (await r.text()).trim();
      throw new unk.FsError(ERRNO.test(code) ? code : r.status === 404 ? "ENOENT" : r.status === 403 ? "EACCES" : "EIO");
    }
    return r;
  }
  async getattr(path) {
    return (await this.req("stat", path)).json();
  }
  async readdir(path) {
    return (await this.req("list", path)).json();
  }
  file(path) {
    return {
      read: async (offset, length) => {
        const r = await this.req("read", path, `&o=${offset}&n=${length}`);
        return new Uint8Array(await r.arrayBuffer());
      },
      getattr: () => this.getattr(path),
    };
  }
  async open(path, flags) {
    if (flags.write || flags.truncate || flags.append) throw new unk.FsError("EROFS");
    const attr = await this.getattr(path);
    if (attr.type !== "file") throw new unk.FsError("EISDIR");
    return this.file(path);
  }
  async readlink(path) {
    throw new unk.FsError("EINVAL");
  }
  statfs() {
    return { bsize: 4096, namelen: 255 };
  }
}

// La stessa cartella, modificabile (impostazione «/work modificabile»).
class HostFsRw extends HostFs {
  file(path) {
    const f = super.file(path);
    f.write = async (offset, data) => (await (await this.req("write", path, `&o=${offset}`, data)).json()).n;
    f.setattr = (attr) => this.setattr(path, attr);
    return f;
  }
  async open(path, flags) {
    const attr = await this.getattr(path);
    if (attr.type !== "file") throw new unk.FsError("EISDIR");
    if (flags.truncate) await this.req("setattr", path, "&size=0", new Uint8Array());
    return this.file(path);
  }
  async create(path, mode) {
    await this.req("create", path, `&m=${mode}`, new Uint8Array());
    return this.file(path);
  }
  async mkdir(path, mode) {
    await this.req("mkdir", path, `&m=${mode}`, new Uint8Array());
  }
  async remove(path, dir) {
    await this.req("remove", path, dir ? "&d=1" : "", new Uint8Array());
  }
  async rename(from, to) {
    await this.req("rename", from, `&to=${encodeURIComponent(to)}`, new Uint8Array());
  }
  async setattr(path, attr) {
    let q = "";
    if (typeof attr.size === "number") q += `&size=${attr.size}`;
    if (typeof attr.mtimeMs === "number") q += `&mtime=${attr.mtimeMs}`;
    if (q) await this.req("setattr", path, q, new Uint8Array());
  }
}

async function start(m) {
  const opts = {
    worker: true,
    distro: { kind: "http", url: new URL("/alpine.erofs", location.href).href },
    memoryMiB: m.mem,
    // Se la memoria chiesta non si riesce a riservare, una più piccola.
    memoryFallbackMiB: [2048, 1024, 512].filter((x) => x < m.mem),
    // Senza il log di boot del kernel (come `--append quiet` della CLI).
    cmdline: "quiet",
    consoleSize: { cols: m.cols, rows: m.rows },
  };
  if (m.wisp) opts.net = { kind: "net", backend: { kind: "wisp", servers: m.wisp } };
  if (m.cpus > 1) opts.cpus = m.cpus;
  if (m.mount) {
    const fs = m.writable ? new HostFsRw(m.id) : new HostFs(m.id);
    opts.mounts = { "/work": { fs, readOnly: !m.writable } };
  }
  let vm;
  try {
    vm = await unk.createKernel(opts);
  } catch (e) {
    post({ t: "err", id: m.id, msg: String(e?.message || e) });
    return;
  }
  const early = booting.get(m.id);
  booting.delete(m.id);
  if (!vms.has(m.id)) {
    // Il pane è stato chiuso mentre il kernel partiva.
    vm.stop?.();
    return;
  }
  vms.set(m.id, vm);
  if (early?.size) vm.resize(early.size.cols, early.size.rows);
  for (const d of early?.input ?? []) vm.write(d);
  vm.onOutput((bytes) => post({ t: "out", id: m.id, d: toB64(bytes) }));
  vm.exited.then(
    (e) => {
      vms.delete(m.id);
      post({ t: "exit", id: m.id, code: typeof e?.code === "number" ? e.code : 0 });
    },
    (e) => {
      vms.delete(m.id);
      post({ t: "err", id: m.id, msg: String(e?.message || e) });
    },
  );
}

window.chrome.webview.addEventListener("message", (e) => {
  const m = e.data;
  switch (m.t) {
    case "start":
      vms.set(m.id, null);
      booting.set(m.id, { size: null, input: [] });
      start(m);
      break;
    case "in": {
      const vm = vms.get(m.id);
      if (vm) vm.write(fromB64(m.d));
      else booting.get(m.id)?.input.push(fromB64(m.d));
      break;
    }
    case "resize": {
      const vm = vms.get(m.id);
      if (vm) vm.resize(m.cols, m.rows);
      else if (booting.has(m.id)) booting.get(m.id).size = { cols: m.cols, rows: m.rows };
      break;
    }
    case "kill": {
      const vm = vms.get(m.id);
      vms.delete(m.id);
      booting.delete(m.id);
      if (vm) Promise.resolve(vm.stop()).catch(() => {});
      break;
    }
  }
});

const jspi = unk.checkJspi?.();
post({ t: "ready", jspi: jspi?.ok ?? true, why: jspi?.reason || "" });
