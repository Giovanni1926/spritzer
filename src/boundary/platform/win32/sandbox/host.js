// Pagina host delle sandbox Linux di spritzer (src/boundary/platform/win32/sandbox/mod.rs).
//
// Gira in un WebView2 nascosto. Tiene un kernel unkernel per pane, ognuno in un Web Worker, e fa
// da ponte con l'app:
//   app → pagina (PostWebMessageAsJson): start, in, resize, kill
//   pagina → app (chrome.webview.postMessage, stringa JSON): ready, out, exit, err
// I byte del terminale viaggiano in base64. La cartella del pane è montata su /work con un file
// system in sola lettura le cui richieste (/fs/<id>/...) le serve l'app.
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

// File system in sola lettura sulla cartella del pane: ogni operazione è una richiesta all'app.
class HostFs {
  constructor(id) {
    this.base = `/fs/${id}/`;
  }
  async #get(op, path, extra = "") {
    const r = await fetch(`${this.base}${op}?p=${encodeURIComponent(path)}${extra}`);
    if (r.status === 404) throw new unk.FsError("ENOENT");
    if (r.status === 403) throw new unk.FsError("EACCES");
    if (!r.ok) throw new unk.FsError("EIO");
    return r;
  }
  async getattr(path) {
    return (await this.#get("stat", path)).json();
  }
  async readdir(path) {
    return (await this.#get("list", path)).json();
  }
  async open(path, flags) {
    if (flags.write || flags.truncate || flags.append) throw new unk.FsError("EROFS");
    const attr = await this.getattr(path);
    if (attr.type !== "file") throw new unk.FsError("EISDIR");
    return {
      read: async (offset, length) => {
        const r = await this.#get("read", path, `&o=${offset}&n=${length}`);
        return new Uint8Array(await r.arrayBuffer());
      },
      getattr: () => this.getattr(path),
    };
  }
  async readlink(path) {
    throw new unk.FsError("EINVAL");
  }
  statfs() {
    return { bsize: 4096, namelen: 255 };
  }
}

async function start(m) {
  const opts = {
    worker: true,
    distro: { kind: "http", url: new URL("/alpine.erofs", location.href).href },
    memoryMiB: m.mem,
    // Senza il log di boot del kernel (come `--append quiet` della CLI).
    cmdline: "quiet",
    consoleSize: { cols: m.cols, rows: m.rows },
  };
  if (m.wisp) opts.net = { kind: "net", backend: { kind: "wisp", servers: m.wisp } };
  if (m.mount) opts.mounts = { "/work": { fs: new HostFs(m.id), readOnly: true } };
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
