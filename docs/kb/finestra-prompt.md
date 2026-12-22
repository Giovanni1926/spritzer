# Finestra del prompt

Il menu «Strumenti» della finestra del prompt raccoglie le analisi sul testo da mandare
all'agente. La finestra non ha una scorciatoia: si apre dal menu Strumenti, dal menu
dell'intestazione del pane agente e dalla proposta all'incolla lungo.

## Controllo dei file di istruzioni

Quando si apre un file di istruzioni (`CLAUDE.md`, `AGENTS.md`, una skill o la memoria), la
finestra mostra:

- il peso di ogni sezione in token stimati e il totale del file;
- il confronto fra due copie (per esempio `CLAUDE.md` e `AGENTS.md`): se il file è identico lo
  dice, altrimenti mostra sezione per sezione quali mancano da una parte e quali sono cambiate,
  con il diff per righe;
- i riferimenti a file o simboli che non esistono nel workspace;
- i rimandi a file grandi letti interi: oltre 10.000 token stimati il file si segnala e si
  propone di indicare la sezione invece del file intero;
- le sezioni che riguardano una sola estensione di file (per esempio solo `.rs`), con la
  proposta di spostarle in `.claude/rules/` con un filtro `paths:`.

In questo repository il controllo segnala che `AGENTS.md` non ha la sezione «Implementazione con
subagenti» presente in `CLAUDE.md` e che nella sezione Documentazione ha in più la nota su
sccache.
