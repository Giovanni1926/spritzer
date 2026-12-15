# Spritzer — avvisi di terze parti

Spritzer è distribuito sotto [Apache-2.0](LICENSE) (vedi anche [NOTICE](NOTICE)). Questo file
elenca il software di altri incluso in `spritzer.exe`, con le licenze e gli avvisi che quelle
licenze chiedono di riportare. Prima i componenti che non arrivano da Cargo, poi tutte le crate
Rust, generate da `Cargo.lock`.

## Componenti non Cargo

### Libreria standard di Rust

La libreria standard di Rust (`std`, `core`, `alloc` e le loro dipendenze interne) è
compilata nell'eseguibile. Licenza: MIT o Apache-2.0, a scelta; Copyright The Rust Project
Developers. Sorgente e dettagli: <https://github.com/rust-lang/rust> (`COPYRIGHT`,
`LICENSE-MIT`, `LICENSE-APACHE`). Il testo di Apache-2.0 è in [LICENSE](LICENSE); il testo MIT è
più sotto.

### Runtime C di Microsoft

Il runtime C di Visual C++ e la Universal CRT sono collegati in modo statico (`+crt-static`),
come previsto dalle condizioni del codice ridistribuibile di Microsoft Visual Studio. Non
richiedono avvisi nel prodotto.

### libghostty-vt (Ghostty)

Emulatore VT di [Ghostty](https://github.com/ghostty-org/ghostty), commit
`a887df42c56f6de86c0fe6da9c4eeca37931e083`, compilato con Zig dalla crate `libghostty-vt-sys` e
collegato in modo statico. Licenza MIT; Copyright (c) 2024 Mitchell Hashimoto, Ghostty
contributors. Nella libreria finiscono anche:

- **Libreria standard di Zig e `compiler_rt`**: MIT; Copyright (c) Zig contributors.
  <https://github.com/ziglang/zig>
- **uucode** 0.2.0: tabelle Unicode per i grafemi e la larghezza dei caratteri. MIT;
  Copyright (c) 2026 Jacob Sandlund. <https://github.com/jacobsandlund/uucode>
- **Unicode Character Database**: i dati da cui uucode genera le tabelle. Licenza Unicode V3
  (testo più sotto).
- **simdutf** 9.0.0: conversione e validazione UTF-8/UTF-16 con SIMD. Apache-2.0 o MIT, a
  scelta (qui MIT); Copyright 2021 The simdutf authors. <https://github.com/simdutf/simdutf>.
  Il rilevamento delle istruzioni della CPU deriva da PyTorch, sotto licenza BSD-3-Clause
  (testo più sotto).
- **Google Highway**: SIMD portabile. Apache-2.0 o BSD-3-Clause, a scelta (qui BSD-3-Clause);
  Copyright (c) The Highway Project Authors. <https://github.com/google/highway>

La build di Ghostty scarica anche altri pacchetti che **non** finiscono in libghostty-vt e
quindi non sono nell'eseguibile; si citano per trasparenza: libxev (MIT, Copyright (c) 2023
Mitchell Hashimoto), z2d 0.10.0 (MPL-2.0, Copyright © 2024-2025 Chris Marchesi) e
ghostty-themes (temi di colore dell'app Ghostty).

#### Testo MIT

Vale per la libreria standard di Rust (insieme ad Apache-2.0), Ghostty, Zig, uucode e simdutf,
ognuno con la propria riga di copyright indicata sopra.

```text
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

#### Google Highway (BSD-3-Clause)

```text
Copyright (c) The Highway Project Authors. All rights reserved.

Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

1.  Redistributions of source code must retain the above copyright notice, this
    list of conditions and the following disclaimer.

2.  Redistributions in binary form must reproduce the above copyright notice,
    this list of conditions and the following disclaimer in the documentation
    and/or other materials provided with the distribution.

3.  Neither the name of the copyright holder nor the names of its
    contributors may be used to endorse or promote products derived from
    this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

#### simdutf: rilevamento della CPU da PyTorch (BSD-3-Clause)

```text
Copyright (c) 2016-     Facebook, Inc            (Adam Paszke)
Copyright (c) 2014-     Facebook, Inc            (Soumith Chintala)
Copyright (c) 2011-2014 Idiap Research Institute (Ronan Collobert)
Copyright (c) 2012-2014 Deepmind Technologies    (Koray Kavukcuoglu)
Copyright (c) 2011-2012 NEC Laboratories America (Koray Kavukcuoglu)
Copyright (c) 2011-2013 NYU                      (Clement Farabet)
Copyright (c) 2006-2010 NEC Laboratories America (Ronan Collobert, Leon Bottou,
Iain Melvin, Jason Weston) Copyright (c) 2006      Idiap Research Institute
(Samy Bengio) Copyright (c) 2001-2004 Idiap Research Institute (Ronan Collobert,
Samy Bengio, Johnny Mariethoz)

All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

3. Neither the names of Facebook, Deepmind Technologies, NYU, NEC Laboratories
America and IDIAP Research Institute nor the names of its contributors may be
   used to endorse or promote products derived from this software without
   specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE
LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
POSSIBILITY OF SUCH DAMAGE.
```

#### Unicode Character Database (Unicode License V3)

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2023 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```

### unkernel (Linux sandbox)

I file di [unkernel](https://github.com/pithings/unkernel) `0.3.0-261211-8c60aa6` sono inclusi
nell'eseguibile come dati compressi e girano dentro WebView2 come programma separato:

- SDK JavaScript (`web.mjs`, `core.mjs`, `client.mjs`, `vk-host.mjs`, `vk-shader.mjs`): MIT,
  Copyright (c) 2026 Pooya Parsa. Testo: `licenses/unkernel/LICENSE-MIT`.
- `unkernel.wasm`: kernel Linux 7.3.8 con le patch di unkernel e initramfs con BusyBox 1.37.0,
  GPL-2.0. Testo: `licenses/unkernel/LICENSE`.
- `alpine.erofs`: immagine di Alpine Linux; ogni pacchetto ha la sua licenza (soprattutto
  GPL-2.0, MIT, BSD), elencata nell'immagine in `/lib/apk/db/installed`.

Gli avvisi completi di unkernel sono in `licenses/unkernel/THIRD-PARTY.md`. I sorgenti GPL sono
allegati a ogni release di Spritzer; l'offerta scritta è in [NOTICE](NOTICE).

### Protocollo Wisp

Il server di rete locale della sandbox implementa il protocollo
[Wisp](https://github.com/MercuryWorkshop/wisp-protocol) v1 di Mercury Workshop. Non contiene
codice di quel progetto: è citato per trasparenza.

### Componenti di sistema non ridistribuiti

- **Oracle Data Provider for .NET, Managed Driver** (`Oracle.ManagedDataAccess.dll`, © Oracle):
  non incluso nel pacchetto. Lo scarica spritzer da nuget.org al primo uso di una connessione
  Oracle senza driver ODBC; è sotto le Oracle Free Distribution, Hosting, and Use Terms and
  Conditions (file `LICENSE.txt` del pacchetto NuGet `Oracle.ManagedDataAccess`).

Spritzer usa Microsoft Edge WebView2 Runtime (browser di debug e Linux sandbox), Direct2D,
DirectWrite e ConPTY. Fanno parte di Windows o si installano a parte con le condizioni di
Microsoft; Spritzer non li include.
