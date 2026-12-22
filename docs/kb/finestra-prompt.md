# Finestra del prompt

La finestra del prompt compone il testo («Prima») da inviare a un pane agente di destinazione e
ne mostra l'anteprima elaborata («Dopo»).

## Bozze

La finestra salva da sola la bozza del testo «Prima» per workspace e destinazione, poco dopo
l'ultima modifica. La bozza si ritrova alla riapertura della finestra e dopo un riavvio o un
crash dell'app. Dopo un invio riuscito la bozza si cancella; «Scarta bozza» la cancella chiedendo
prima conferma (annullando, la bozza resta).

Ogni workspace e ogni pane agente di destinazione hanno la loro bozza: la stessa destinazione in
workspace diversi non si mescola, e destinazioni diverse nello stesso workspace hanno ciascuna la
propria. Il limite è di 200 KB di testo: oltre, la bozza non si aggiorna e resta la precedente.
Le bozze stanno in `%LOCALAPPDATA%\spritzer\prompt-drafts\` (un file JSON per workspace) e non si
cancellano alla chiusura dell'app.
