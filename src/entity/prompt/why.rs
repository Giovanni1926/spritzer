//! Il «perché» delle note del Prompt Cleaner: che cosa succede all'agente se il testo resta così.
//!
//! Il messaggio di una nota dice che cosa è stato trovato e come sistemarlo; il motivo sta qui, uno
//! per famiglia, così ogni nota ne ha uno e la vista lo mostra sempre allo stesso posto.

use super::review::Family;
use crate::entity::i18n::Lang;

impl Family {
    /// Il motivo della nota nella lingua dell'interfaccia: una frase, senza ripetere il messaggio.
    pub fn why(self, lang: Lang) -> &'static str {
        let (it, en) = self.why_texts();
        match lang {
            Lang::It => it,
            Lang::En => en,
        }
    }

    fn why_texts(self) -> (&'static str, &'static str) {
        match self {
            // Da decidere.
            Family::FileRiferimento => (
                "Se il nome non porta a un punto preciso, l'agente lo cerca da solo e può lavorare sul file sbagliato.",
                "If the name does not lead to one exact place, the agent searches on its own and may work on the wrong file.",
            ),
            Family::CopiaIstruzioni => (
                "Ogni agente legge il suo file di istruzioni: se le copie divergono, seguono regole diverse.",
                "Each agent reads its own instruction file: when the copies differ, they follow different rules.",
            ),
            Family::TermineAltrove => (
                "Hai già usato questa parola per un'altra cosa: l'agente può continuare a intendere quella di prima.",
                "You already used this word for something else: the agent may still take it with the earlier meaning.",
            ),
            Family::Variabile => (
                "La variabile si sostituisce all'invio: senza un valore l'agente riceve il segnaposto così com'è.",
                "The variable is replaced when you send: without a value the agent gets the placeholder as it is.",
            ),
            Family::FileNonSalvato => (
                "L'agente legge il file dal disco: le modifiche ancora aperte nell'editor non le vede.",
                "The agent reads the file from disk: it does not see the changes still open in the editor.",
            ),
            Family::OperazioneRischiosa => (
                "È un'operazione difficile da annullare: senza un limite scritto, quanto estenderla lo decide l'agente.",
                "This is hard to undo: without a written limit, the agent decides how far to take it.",
            ),
            Family::AffermazioneSmentita => (
                "L'agente parte da quello che scrivi: se nel codice non è così, cerca un problema che non c'è.",
                "The agent starts from what you write: if the code says otherwise, it looks for a problem that is not there.",
            ),
            Family::TabellaInesistente => (
                "Con un nome che non è nel database l'agente scrive una query che fallisce o ne sceglie un'altra.",
                "With a name that is not in the database, the agent writes a query that fails or picks another table.",
            ),
            Family::MaterialeTagliato => (
                "All'agente manca la parte tagliata: può inventarla o darla per vista.",
                "The agent is missing the part that was cut: it may make it up or assume it has seen it.",
            ),
            Family::VincoloProgetto => (
                "Il progetto ha una regola scritta su questo punto: se il prompt non ne tiene conto, l'agente la viola.",
                "The project has a written rule about this: if the prompt ignores it, the agent will break it.",
            ),
            Family::ContrastoRichieste => (
                "L'agente può seguirne una sola, e quale delle due la sceglie lui.",
                "The agent can only follow one of them, and it will choose which.",
            ),
            // Consigli.
            Family::RiferimentoOrfano => (
                "L'agente deve indovinare di che cosa parli, e se sbaglia lavora sulla cosa sbagliata.",
                "The agent has to guess what you mean, and a wrong guess means work on the wrong thing.",
            ),
            Family::RipetizioneRichieste => (
                "Letta due volte può sembrare due lavori diversi; se poi ne correggi una sola, si contraddicono.",
                "Read twice, it can look like two separate jobs; if you later change only one, they contradict each other.",
            ),
            Family::FraseEstranea => (
                "L'agente prova a tenere conto di tutto quello che legge, anche di una frase finita qui per sbaglio.",
                "The agent tries to account for everything it reads, even a sentence that ended up here by mistake.",
            ),
            Family::VerificaAssente => (
                "Senza una prova da eseguire l'agente si ferma quando il lavoro gli sembra finito, non quando funziona.",
                "Without a check to run, the agent stops when the work looks done to it, not when it works.",
            ),
            Family::SessioneNuova => (
                "La conversazione vecchia si rilegge a ogni messaggio: consuma token e porta dentro cose che non servono più.",
                "The old conversation is read again with every message: it uses tokens and brings in things you no longer need.",
            ),
            Family::NotaPassaggio => (
                "La compattazione riassume la conversazione e può perdere dettagli: la nota li porta nella sessione nuova.",
                "Compaction summarises the conversation and can lose details: the note carries them into the new session.",
            ),
            Family::CaselleMancanti => (
                "Per questo tipo di compito è un'informazione che serve: se manca, l'agente la cerca o la suppone.",
                "This kind of task needs that information: when it is missing, the agent looks for it or assumes it.",
            ),
            Family::RispostaDomanda => (
                "Il testo è una domanda: ti aspetta una risposta, non una modifica ai file.",
                "The text is a question: expect an answer, not changes to the files.",
            ),
            Family::ConsegnaBranchCondiviso => (
                "Qui si uniscono i lavori di tutti: se non dici come consegnare, l'agente può fare commit e push direttamente qui.",
                "Everyone's work comes together here: if you do not say how to deliver, the agent may commit and push right here.",
            ),
            Family::DivisioneLavoro => (
                "Le richieste toccano file diversi: agenti separati possono lavorarci insieme senza intralciarsi.",
                "The requests touch different files: separate agents can work on them at once without getting in each other's way.",
            ),
            Family::FileProbabile => (
                "Hai descritto il file senza nominarlo: con il percorso l'agente non deve cercarlo né indovinarlo.",
                "You described the file without naming it: with the path, the agent does not have to search or guess.",
            ),
            Family::Contraddizioni => (
                "L'agente può seguire una sola delle due regole, e quale la sceglie lui.",
                "The agent can only follow one of the two rules, and it will choose which.",
            ),
            Family::VerbiVaghi => (
                "«Sistema» o «migliora» da soli non dicono che cosa cambiare: l'agente decide da sé dove e quanto intervenire.",
                "“Fix” or “improve” alone do not say what to change: the agent decides where to act and how much.",
            ),
            Family::RequisitiAttenuati => (
                "Con queste parole la richiesta diventa facoltativa: l'agente può saltarla e considerare finito il lavoro.",
                "These words make the request optional: the agent may skip it and still consider the work done.",
            ),
            Family::RichiesteSparse => (
                "Dentro un paragrafo una richiesta si salta facilmente; in un elenco si controllano una per una.",
                "A request inside a paragraph is easy to miss; in a list each one can be checked off.",
            ),
            Family::FormaRisposta => (
                "Se non dici come vuoi la risposta, l'agente sceglie da sé formato e lunghezza.",
                "If you do not say how you want the answer, the agent picks the format and length itself.",
            ),
            Family::MaterialeNonDelimitato => (
                "Senza un confine l'agente può prendere una riga del materiale per una tua richiesta.",
                "Without a boundary, the agent may take a line of the material for one of your requests.",
            ),
            Family::Negazioni => (
                "«Non fare X» esclude una strada ma non dice quale prendere: la scelta resta all'agente.",
                "“Do not do X” rules out one way but does not say which to take: the choice is left to the agent.",
            ),
            Family::FormuleAVuoto => (
                "Non indica nessuna azione in più: occupa spazio e l'agente lavora come prima.",
                "It does not ask for any extra action: it takes up space and the agent works as before.",
            ),
            Family::Enfasi => (
                "Se una regola grida, le altre sembrano meno importanti e l'agente può applicarla anche dove non serve.",
                "When one rule shouts, the others look less important, and the agent may apply it where it does not belong.",
            ),
            Family::TabelleNonCollegate => (
                "Senza una chiave esterna fra le tabelle l'agente deve indovinare le colonne della join.",
                "Without a foreign key between the tables, the agent has to guess the join columns.",
            ),
            Family::Link => (
                "L'agente apre il link senza il tuo accesso: se la pagina non risponde, lavora senza quel contenuto.",
                "The agent opens the link without your login: if the page does not load, it works without that content.",
            ),
            Family::BudgetProgetto => (
                "Il progetto fissa un limite di token: il testo oltre il limite si paga a ogni messaggio della sessione.",
                "The project sets a token limit: text beyond it is paid for with every message of the session.",
            ),
            Family::VincoliNonValidi => (
                "Finché il file dei vincoli non si legge, le regole del progetto non vengono controllate.",
                "Until the constraints file can be read, the project rules are not checked.",
            ),
            Family::FileGrande => (
                "Un file citato per intero può entrare tutto nel contesto, anche se ne serve una sezione sola.",
                "A file cited as a whole may be loaded in full, even when only one section is needed.",
            ),
            Family::RegolaPercorsi => (
                "Così la regola si carica in ogni sessione, anche quando non si toccano quei file.",
                "As it is, the rule loads in every session, even when those files are not touched.",
            ),
            // Ortografia.
            Family::ParolaSconosciuta => (
                "Una parola scritta male può diventare un nome che l'agente cerca e non trova.",
                "A misspelled word can turn into a name the agent looks for and cannot find.",
            ),
            Family::DoppieMaiuscole | Family::SpazioPunteggiatura | Family::Apostrofo => (
                "È solo una svista di battitura: il senso non cambia.",
                "It is only a typing slip: the meaning does not change.",
            ),
            // Informazioni.
            Family::ConnessioneUsata => (
                "Più connessioni hanno tabelle con questi nomi: controlla che sia quella che intendi.",
                "More than one connection has tables with these names: check that this is the one you mean.",
            ),
            Family::AffermazioneConfermata => (
                "Quello che scrivi è stato confrontato con il codice e corrisponde.",
                "What you wrote was compared with the code, and it matches.",
            ),
            Family::DatiPersonali => (
                "Quello che invii arriva al fornitore del modello: i dati personali di solito non servono al compito.",
                "What you send reaches the model provider: personal data is usually not needed for the task.",
            ),
            Family::IstruzioniMateriale => (
                "Un testo incollato può contenere ordini scritti da altri, e l'agente potrebbe prenderli per tuoi.",
                "Pasted text can contain orders written by someone else, and the agent might take them as yours.",
            ),
            Family::RaggioAzione => (
                "Se cambi questo simbolo, i punti che lo usano possono smettere di funzionare.",
                "If you change this symbol, the places that use it may stop working.",
            ),
            Family::StimaCompito => (
                "Serve a capire se conviene dividere il lavoro: più file e aree tocca, più è facile che resti a metà.",
                "It helps you decide whether to split the work: the more files and areas it touches, the easier it is to leave it half done.",
            ),
            Family::TestoRipetuto => (
                "Lo riscrivi ogni volta: in un comando o in un file di istruzioni resta uguale e non lo dimentichi.",
                "You write it every time: in a command or an instruction file it stays the same and you cannot forget it.",
            ),
            Family::ConflittoIstruzioni => (
                "L'agente riceve anche quel file: con due indicazioni opposte può seguire quella che non vuoi.",
                "The agent also receives that file: with two opposite directions, it may follow the one you do not want.",
            ),
            Family::PesoIstruzioni => (
                "Le istruzioni si caricano in ogni sessione: il loro peso si paga ogni volta.",
                "Instructions load in every session: you pay for their weight each time.",
            ),
            Family::RiferimentiIstruzioni => (
                "Un riferimento che non esiste più manda l'agente a cercare un file o un simbolo che non c'è.",
                "A reference that no longer exists sends the agent looking for a file or symbol that is not there.",
            ),
            Family::Menzione => (
                "Il nome porta a un punto preciso del progetto: l'agente riceve quello.",
                "The name leads to one exact place in the project: that is what the agent receives.",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_family_says_why_in_both_languages() {
        for &family in Family::ALL {
            let (it, en) = (family.why(Lang::It), family.why(Lang::En));
            assert_ne!(it, en, "{family:?}");
            for why in [it, en] {
                assert!(why.ends_with('.') && !why.contains("  "), "{family:?}: {why}");
                // Tre righe nel pannello più stretto: oltre, il motivo non si legge a colpo d'occhio.
                assert!((20..=130).contains(&why.chars().count()), "{family:?} ({}): {why}", why.chars().count());
            }
        }
    }
}
