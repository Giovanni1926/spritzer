//! Ricerca parallela interrompibile (piano §5.B.2 e §5.C): candidati da `entity::index::plan`,
//! verifica esatta con `entity::text::search::Searcher` su un pool a priorità normale (buffer
//! riusato da 64 KB per thread, binari e file oltre `MAX_FILE_BYTES` saltati, prefiltro sul file
//! intero), documenti non salvati cercati in memoria al posto del disco, risultati a lotti ogni
//! ~25 ms con `Wake::Search`. In *dumb mode* i candidati sono tutti i file della scoperta.
//!
//! Ondata 2, agente 2d.
