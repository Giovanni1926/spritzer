# Finestra del prompt

## File `.prompt.md` nel workspace

Un prompt lungo può vivere come file Markdown nel workspace: il nome finisce in `.prompt.md`
(maiuscole indifferenti). Nell'albero e nelle ricerche si riconosce dal segno dedicato `>_` e si
apre nell'editor in modifica; il file contiene solo il testo del prompt, senza «Dopo» né note né
metadati, e `Ctrl+S` lo salva conservando fine riga, BOM e caratteri Unicode. Vale anche per
percorsi con spazi e caratteri accentati; un file mancante parte vuoto e nasce al primo
salvataggio. Tutto quanto sopra è descritto anche in [editor.md](editor.md#file-di-prompt-promptmd).

La finestra del prompt con le sezioni «Prima», «Dopo» e le note usa lo stesso formato: aprendo un
`.prompt.md` riempie il «Prima» con il testo del file e rigenera il «Dopo» all'apertura; «Salva»
nel «Prima» (anche `Ctrl+S`) scrive il solo testo del «Prima» nel file, e le modifiche fatte nel
file in editor si riflettono nella finestra. Chiusa senza salvare, la finestra non tocca il file.
