-- Schema di prova per le connessioni Oracle di spritzer, eseguito da scripts/oracle-test.ps1 nel
-- sqlplus del container. Argomenti: 1 = utente, 2 = password, 3 = contenitore (FREEPDB1 o CDB$ROOT).
-- Ricrea l'utente da zero: tutto quello che c'era nel suo schema si perde.
whenever sqlerror exit failure
set define on verify off feedback off echo off serveroutput on

alter session set container = &3;

begin
  for u in (select username from dba_users where username = upper('&1')) loop
    execute immediate 'drop user ' || u.username || ' cascade';
  end loop;
  -- L'immagine «lite» non ha il tablespace USERS: lo si crea accanto a SYSTEM.
  for t in (
    select regexp_replace(min(file_name), '[^/]+$') cartella from dba_data_files
    where tablespace_name = 'SYSTEM'
      and not exists (select 1 from dba_tablespaces where tablespace_name = 'USERS')
    having count(*) > 0
  ) loop
    execute immediate 'create tablespace users datafile ''' || t.cartella || 'users01.dbf'' size 50m autoextend on next 50m maxsize 2g';
  end loop;
end;
/
create user &1 identified by "&2" default tablespace users quota unlimited on users;
grant create session, create table, create view, create sequence, create procedure, create trigger, create type, create synonym, create materialized view to &1;
alter session set current_schema = &1;

create table reparti (
  id    number(6) generated always as identity primary key,
  nome  varchar2(60 char) not null unique,
  citta varchar2(60 char)
);
create table dipendenti (
  id         number(10) primary key,
  nome       varchar2(80 char) not null,
  reparto_id number(6) not null references reparti (id),
  stipendio  number(10,2),
  assunto_il date default sysdate not null,
  note       varchar2(200 char)
);
create index dipendenti_reparto on dipendenti (reparto_id);
comment on table dipendenti is '5000 righe: prova di «carica altre righe»';
comment on column dipendenti.stipendio is 'Lordo annuo, vuoto ogni 10 righe';

insert into reparti (nome, citta) values ('Amministrazione', 'Padova');
insert into reparti (nome, citta) values ('Qualità', 'Forlì');
insert into reparti (nome, citta) values ('Ricerca e sviluppo', 'København');
insert into dipendenti (id, nome, reparto_id, stipendio, assunto_il)
  select level, 'Dipendente ' || level, mod(level, 3) + 1,
         case when mod(level, 10) = 0 then null else 20000 + level * 7.35 end,
         date '2015-01-01' + mod(level, 4000)
  from dual connect by level <= 5000;

-- Una colonna per tipo: riga piena, riga tutta NULL, valori ai limiti.
create table tipi (
  id          number primary key,
  intero      number(38),
  decimale    number(20,6),
  reale_bin   binary_double,
  testo       varchar2(4000),
  testo_n     nvarchar2(200),
  fisso       char(10),
  data        date,
  istante     timestamp(6),
  istante_tz  timestamp(6) with time zone,
  istante_ltz timestamp(6) with local time zone,
  durata      interval day to second,
  durata_ym   interval year to month,
  grezzo      raw(16),
  clob_       clob,
  blob_       blob
);
insert into tipi values (1, 12345678901234567890123456789012345678, 1234.567891, 1.5e300d,
  'àèìòù € «virgolette»', n'日本語 🍹', 'abc', to_date('2026-12-16 10:11:12', 'YYYY-MM-DD HH24:MI:SS'),
  timestamp '2026-12-16 10:11:12.123456', timestamp '2026-12-16 10:11:12.123456 +01:00',
  timestamp '2026-12-16 10:11:12.123456', interval '3 04:05:06.789' day to second,
  interval '2-7' year to month, hextoraw('DEADBEEF00112233'), 'CLOB breve', hextoraw('00FF10'));
insert into tipi (id) values (2);
insert into tipi (id, intero, decimale, reale_bin, testo, data) values (3, -1, -0.000001, -1e-10d, rpad('x', 4000, 'x'), date '0001-01-01');
declare
  c clob;
begin
  insert into tipi (id, testo, clob_) values (4, 'CLOB da 320.000 caratteri', empty_clob()) returning clob_ into c;
  for i in 1 .. 10 loop
    dbms_lob.writeappend(c, 32000, rpad('riga ' || i || ' ', 32000, '.'));
  end loop;
end;
/

create view dipendenti_per_reparto as
  select r.nome reparto, count(*) quanti, round(avg(d.stipendio), 2) stipendio_medio
  from reparti r join dipendenti d on d.reparto_id = r.id
  group by r.nome;
create sequence numeri start with 1000;
create synonym persone for dipendenti;

create or replace function raddoppia(n number) return number is
begin
  return n * 2;
end;
/
create or replace procedure aumenta(p_reparto number, p_percento number) is
begin
  update dipendenti set stipendio = stipendio * (1 + p_percento / 100) where reparto_id = p_reparto;
  dbms_output.put_line(sql%rowcount || ' righe aggiornate');
end;
/
create or replace package paghe is
  function totale(p_reparto number) return number;
end;
/
create or replace package body paghe is
  function totale(p_reparto number) return number is
    t number;
  begin
    select sum(stipendio) into t from dipendenti where reparto_id = p_reparto;
    return t;
  end;
end;
/
commit;

-- Un oggetto PL/SQL non valido non fa fallire lo script: lo si controlla qui.
declare
  n number;
begin
  select count(*) into n from dba_objects where owner = upper('&1') and status <> 'VALID';
  if n > 0 then
    raise_application_error(-20001, n || ' oggetti non validi');
  end if;
end;
/
prompt schema &1 pronto in &3
exit
