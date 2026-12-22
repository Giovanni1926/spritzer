# Finestra del prompt

La finestra del prompt riunisce in un posto il testo da mandare all'agente («Prima», dove scrivi o
incolli) e il testo che partirà («Dopo», in sola lettura). Si apre dal menu Strumenti, dal menu
dell'intestazione di un pane agente e dalla proposta all'incolla lungo.

## Screenshot di una regione

Nel «Prima» il pulsante «Cattura» (e una scorciatoia) fa scegliere una regione dello schermo:

- Spritzer si nasconde, lo schermo si oscura e resta visibile la regione che trascini col tasto
  sinistro; sotto la selezione compaiono la cornice e la dimensione in pixel.
- `Esc` (o chiudere la selezione) annulla senza aggiungere nulla.
- Trascinamento più corto di 2×2 pixel: si continua a scegliere invece di catturare un puntino.

La cattura salva un PNG in `%LOCALAPPDATA%\spritzer\captures\` e aggiunge al «Prima» un allegato
immagine con la miniatura (al più 160×100 pixel); si toglie dall'elenco degli allegati con «×».
All'invio il percorso del PNG compare fra i riferimenti in coda al «Dopo» come
`Screenshot: `<percorso>``.

Limiti: al massimo 10 allegati nel prompt; uno screenshot può essere al più di 40 megapixel
(regione più grande: la finestra lo dice e non aggiunge nulla) e il PNG al più di 10 MB. Se la
cattura, la codifica o il salvataggio non riescono, la finestra lo dice e non aggiunge l'allegato.
