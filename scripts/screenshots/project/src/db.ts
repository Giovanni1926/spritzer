import Database from "better-sqlite3";

export const db = new Database(process.env.SHOP_DB ?? "db/shop.db");
db.pragma("journal_mode = WAL");
