"""Converte un modello NLI XLM-RoBERTa nei quattro file letti da Spritzer (analisi della prosa).

Spritzer legge anche `deberta-v2` con i pesi a 4 bit, come il v6, ma questo script non lo scrive.

Da una cartella con ONNX (`onnx/model.onnx` o `model.onnx`) o da una cartella Hugging Face
(`model.safetensors` o `pytorch_model.bin`), sempre con `config.json` e `tokenizer.json`, a:

    model.safetensors   pesi f32, nomi e verso di Hugging Face (righe = uscite)
    config.json         com'è nella sorgente
    tokenizer.json      com'è nella sorgente
    model.json          profilo (src/entity/nli/profile.rs): livello, ampiezza, soglie, cornice

Alla fine stampa byte e SHA-256 da riportare in src/boundary/system/prose/models.rs.

    uv run --python 3.12 --with onnx --with numpy --with safetensors python scripts/convert-nli.py SORGENTE USCITA
    (con --with torch se la sorgente ha solo pytorch_model.bin)

Teste riconosciute: `classifier.dense` + tanh + `classifier.out_proj`, oppure `head_nli` lineare (un
solo strato) con `head_prompt` lineare facoltativa. Un modello distillato con `head_nli.dense` + tanh
+ `head_nli.out_proj`, come il v5, viene rifiutato: prima di convertirlo rinomina `head_nli.*` in
`classifier.*` e togli `head_prompt.*`, che Spritzer accetta solo insieme alla `head_nli` lineare.
Senza `head_prompt` la nota sui verbi vaghi viene dalle sole regole.

Da PyTorch basta `torch.save(modello.state_dict(),
"pytorch_model.bin")`; un ONNX va bene solo se scritto con `torch.onnx.export(..., dynamo=False)`,
perché quello nuovo cambia i nomi dei pesi. I pesi convertiti non vanno nel repository.
"""

import argparse
import hashlib
import json
import re
import shutil
import sys
from pathlib import Path

import numpy as np
from safetensors.numpy import load_file, save_file

# Tensori che il calcolo non usa.
UNUSED = re.compile(r"(^|\.)(pooler\.|lm_head\.)|position_ids$")
# Valori predefiniti di `Thresholds` in profile.rs: solo per controllare i nomi.
THRESHOLDS = [
    "contrast_both",
    "contrast_alone",
    "contrast_alone_entailment",
    "contrast_backed",
    "contrast_backed_entailment",
    "contrast_allowed",
    "repetition",
    "repetition_contrast",
]


def fail(message):
    sys.exit(f"errore: {message}")


def from_onnx(path):
    """Pesi per nome Hugging Face, seguendo i nodi del grafo.

    Embedding, bias e LayerNorm hanno già il loro nome. I pesi dei MatMul sono anonimi e trasposti
    (ingressi × uscite): il nome si ricava dal bias sommato al risultato del nodo, e deve coincidere
    con il percorso del nodo stesso.
    """
    import onnx
    from onnx import numpy_helper

    model = onnx.load(str(path))
    graph = model.graph
    init = {t.name: t for t in graph.initializer}
    # L'esportatore di PyTorch unisce i tensori uguali con un nodo Identity.
    alias = {n.output[0]: n.input[0] for n in graph.node if n.op_type == "Identity" and n.input[0] in init}
    users = {}
    for node in graph.node:
        if node.op_type in ("DynamicQuantizeLinear", "MatMulInteger", "QLinearMatMul", "DequantizeLinear"):
            fail("modello quantizzato: serve quello in f32")
        for name in node.input:
            users.setdefault(name, []).append(node)

    def tensor(name):
        name = alias.get(name, name)
        return numpy_helper.to_array(init[name]) if name in init else None

    def is_const(name):
        return alias.get(name, name) in init

    out = {}

    def put(name, value):
        if name in out and not np.array_equal(out[name], value):
            fail(f"due valori diversi per {name}")
        out[name] = value

    named = re.compile(r"\.(weight|bias)$")
    for name, t in init.items():
        if named.search(name):
            put(name, numpy_helper.to_array(t))
    for name, source in alias.items():
        if named.search(name):
            put(name, tensor(source))

    for node in graph.node:
        path_name = node.name.strip("/").replace("/", ".")
        if node.op_type == "MatMul" and is_const(node.input[1]):
            weight = tensor(node.input[1])
            if weight.ndim != 2:
                continue
            by_path = path_name.removesuffix(".MatMul")
            by_bias = None
            for add in users.get(node.output[0], []):
                if add.op_type != "Add":
                    continue
                for other in add.input:
                    if other != node.output[0] and other.endswith(".bias"):
                        by_bias = other.removesuffix(".bias")
            name = by_bias or by_path
            if not name or (by_bias and by_path and by_bias != by_path):
                fail(f"non riconosco il peso del nodo {node.name or node.output[0]}: serve un ONNX con dynamo=False, o i pesi di PyTorch")
            put(f"{name}.weight", weight.T)
        elif node.op_type == "Gemm" and is_const(node.input[1]):
            attrs = {a.name: onnx.helper.get_attribute_value(a) for a in node.attribute}
            if attrs.get("alpha", 1.0) != 1.0 or attrs.get("beta", 1.0) != 1.0 or attrs.get("transA", 0):
                fail(f"Gemm con attributi non previsti: {node.name}")
            name = path_name.removesuffix(".Gemm")
            weight = tensor(node.input[1])
            put_name = node.input[1] if named.search(node.input[1]) else f"{name}.weight"
            out[put_name] = weight if attrs.get("transB", 0) else weight.T
            if len(node.input) > 2 and not named.search(node.input[2]):
                put(f"{name}.bias", tensor(node.input[2]))
    return out


def from_hugging_face(folder):
    if (folder / "model.safetensors").exists():
        try:
            return load_file(str(folder / "model.safetensors"))
        except (TypeError, KeyError) as e:
            fail(f"model.safetensors in un formato che numpy non legge ({e})")
    import torch

    state = torch.load(str(folder / "pytorch_model.bin"), map_location="cpu", weights_only=True)
    return {k: v.to(torch.float32).numpy() for k, v in state.items() if v.is_floating_point()}


def check(tensors, config):
    """Nomi e forme attesi da src/entity/nli/encoder.rs."""
    key = "embeddings.word_embeddings.weight"
    prefix = next((n[: -len(key)] for n in tensors if n.endswith(key)), None)
    if prefix is None:
        fail(f"manca {key}")
    h, ffn = config["hidden_size"], config["intermediate_size"]
    want = {
        f"{prefix}{key}": (config["vocab_size"], h),
        f"{prefix}embeddings.position_embeddings.weight": (config["max_position_embeddings"], h),
        f"{prefix}embeddings.LayerNorm.weight": (h,),
        f"{prefix}embeddings.LayerNorm.bias": (h,),
    }
    for i in range(config["num_hidden_layers"]):
        layer = f"{prefix}encoder.layer.{i}."
        for part, rows, cols in [
            ("attention.self.query", h, h),
            ("attention.self.key", h, h),
            ("attention.self.value", h, h),
            ("attention.output.dense", h, h),
            ("intermediate.dense", ffn, h),
            ("output.dense", h, ffn),
        ]:
            want[f"{layer}{part}.weight"] = (rows, cols)
            want[f"{layer}{part}.bias"] = (rows,)
        for part in ("attention.output.LayerNorm", "output.LayerNorm"):
            want[f"{layer}{part}.weight"] = want[f"{layer}{part}.bias"] = (h,)
    if "classifier.dense.weight" in tensors:
        want |= {
            "classifier.dense.weight": (h, h),
            "classifier.dense.bias": (h,),
            "classifier.out_proj.weight": (3, h),
            "classifier.out_proj.bias": (3,),
        }
    elif "head_nli.weight" in tensors:
        want |= {"head_nli.weight": (3, h), "head_nli.bias": (3,)}
        if "head_prompt.weight" in tensors:
            want |= {"head_prompt.weight": (3, h), "head_prompt.bias": (3,)}
    else:
        fail("nessuna testa riconosciuta (classifier.dense/out_proj o head_nli)")
    for name, shape in want.items():
        if name not in tensors:
            fail(f"manca {name}")
        if tensors[name].shape != shape:
            fail(f"{name}: forma {tensors[name].shape}, attesa {shape}")
    token_types = f"{prefix}embeddings.token_type_embeddings.weight"
    extra = sorted(set(tensors) - set(want) - {token_types})
    if extra:
        fail(f"tensori non previsti: {', '.join(extra[:8])}")
    return len(want)


def main():
    ap = argparse.ArgumentParser(description="Converte un modello NLI per Spritzer")
    ap.add_argument("source", type=Path, help="cartella con ONNX o cartella Hugging Face")
    ap.add_argument("out", type=Path, help="cartella di uscita, fuori dal repository")
    ap.add_argument("--name", help="nome nel profilo (predefinito: la cartella di uscita)")
    ap.add_argument("--level", choices=["advise", "decide"], default="advise")
    ap.add_argument("--breadth", choices=["filtered", "wide"], default="filtered")
    ap.add_argument("--max-pairs", type=int, default=40)
    ap.add_argument("--frame", default="Il sistema deve rispettare questa regola: {}")
    ap.add_argument("--threshold", action="append", default=[], metavar="NOME=VALORE", help="una soglia diversa dalla predefinita")
    args = ap.parse_args()

    if "{}" not in args.frame:
        fail("la cornice deve contenere {}")
    thresholds = {}
    for item in args.threshold:
        name, _, value = item.partition("=")
        if name not in THRESHOLDS:
            fail(f"soglia sconosciuta: {name} (sono {', '.join(THRESHOLDS)})")
        try:
            thresholds[name] = float(value)
        except ValueError:
            fail(f"valore non valido per {name}: {value}")

    source, out = args.source, args.out
    if out.resolve() == source.resolve():
        fail("l'uscita deve essere un'altra cartella")
    for name in ("config.json", "tokenizer.json"):
        if not (source / name).exists():
            fail(f"manca {source / name}")
    config = json.loads((source / "config.json").read_text(encoding="utf-8"))
    onnx_file = next((p for p in (source / "onnx" / "model.onnx", source / "model.onnx") if p.exists()), None)
    if onnx_file:
        tensors = from_onnx(onnx_file)
    elif (source / "model.safetensors").exists() or (source / "pytorch_model.bin").exists():
        tensors = from_hugging_face(source)
    else:
        fail(f"in {source} non c'è né ONNX né un modello Hugging Face")

    tensors = {
        name: np.ascontiguousarray(value, dtype=np.float32)
        for name, value in tensors.items()
        if not UNUSED.search(name)
    }
    count = check(tensors, config)

    out.mkdir(parents=True, exist_ok=True)
    save_file(tensors, str(out / "model.safetensors"))
    for name in ("config.json", "tokenizer.json"):
        shutil.copyfile(source / name, out / name)
    profile = {
        "name": args.name or out.resolve().name,
        "level": args.level,
        "breadth": args.breadth,
        "max_pairs": args.max_pairs,
        "frame": args.frame,
    }
    if thresholds:
        profile["thresholds"] = thresholds
    (out / "model.json").write_bytes((json.dumps(profile, ensure_ascii=False, indent=2) + "\n").encode("utf-8"))

    print(f"{count} tensori verificati, {sum(t.size for t in tensors.values()):,} valori")
    for name in ("model.safetensors", "config.json", "tokenizer.json", "model.json"):
        data = (out / name).read_bytes()
        print(f"{name:18} {len(data):>11}  {hashlib.sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
