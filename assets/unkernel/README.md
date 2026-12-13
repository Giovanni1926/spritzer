# unkernel incluso in spritzer

File del pacchetto npm [`unkernel`](https://github.com/pithings/unkernel) versione
`0.3.0-261211-8c60aa6`, compressi con gzip e inclusi nell'eseguibile da
`src/boundary/platform/win32/sandbox/assets.rs` per la «Linux sandbox».

| File | Origine |
|---|---|
| `unkernel.wasm.gz` | `dist/unkernel.wasm` (kernel Linux 7.3.8 + initramfs, GPL-2.0) |
| `web.mjs.gz` | `dist/web.mjs` (SDK web, MIT) |
| `core.mjs.gz`, `client.mjs.gz`, `vk-host.mjs.gz`, `vk-shader.mjs.gz` | `dist/_chunks/` (SDK, MIT) |
| `alpine.erofs.gz` | `alpine.erofs` della release GitHub `v0.3.0-261211-8c60aa6` (Alpine Linux, licenze dei singoli pacchetti) |

Licenze: [LICENSE](LICENSE) (GPL-2.0 del kernel e delle parti GPL),
[LICENSE-MIT](LICENSE-MIT) (SDK JavaScript), [THIRD-PARTY.md](THIRD-PARTY.md) (componenti di
terze parti). I sorgenti di questa versione sono nel repository di unkernel al commit
`8c60aa6` e nella sua release `v0.3.0-261211-8c60aa6`; i sorgenti dei pacchetti Alpine su
<https://gitlab.alpinelinux.org/alpine/aports>.

Per aggiornare: `npm pack unkernel@<versione>`, ricomprimere gli stessi file con `gzip -9`,
scaricare `alpine.erofs` dalla release corrispondente e cambiare `VERSION` in `assets.rs`.
