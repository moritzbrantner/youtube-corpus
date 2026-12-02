//! Postgres `TIMESTAMPTZ` access for `jiff::Timestamp`.
//!
//! sqlx 0.9 has no jiff integration, so values travel through
//! `jiff_sqlx::Timestamp`. These helpers keep call sites typed as plain
//! `jiff::Timestamp` / `Option<jiff::Timestamp>`.

use jiff::Timestamp;
use sqlx::{postgres::PgRow, Row};

/// A Rust timestamp type that can be read from a `TIMESTAMPTZ` column.
pub trait DbTimestamp: Sized {
    /// Reads `column` from `row`.
    fn read(row: &PgRow, column: &str) -> Result<Self, sqlx::Error>;
}

impl DbTimestamp for Timestamp {
    fn read(row: &PgRow, column: &str) -> Result<Self, sqlx::Error> {
        Ok(row.try_get::<jiff_sqlx::Timestamp, _>(column)?.to_jiff())
    }
}

impl DbTimestamp for Option<Timestamp> {
    fn read(row: &PgRow, column: &str) -> Result<Self, sqlx::Error> {
        Ok(row
            .try_get::<Option<jiff_sqlx::Timestamp>, _>(column)?
            .map(jiff_sqlx::Timestamp::to_jiff))
    }
}

/// Reads a timestamp column; the target type picks nullable or not.
pub fn get_ts<T: DbTimestamp>(row: &PgRow, column: &str) -> Result<T, sqlx::Error> {
    T::read(row, column)
}

/// A timestamp value that can be bound as a `TIMESTAMPTZ` parameter.
pub trait IntoDbTimestamp {
    /// The sqlx-encodable form.
    type Db;
    /// Converts for binding.
    fn into_db(self) -> Self::Db;
}

impl IntoDbTimestamp for Timestamp {
    type Db = jiff_sqlx::Timestamp;
    fn into_db(self) -> Self::Db {
        self.into()
    }
}

impl IntoDbTimestamp for &Timestamp {
    type Db = jiff_sqlx::Timestamp;
    fn into_db(self) -> Self::Db {
        (*self).into()
    }
}

impl IntoDbTimestamp for Option<Timestamp> {
    type Db = Option<jiff_sqlx::Timestamp>;
    fn into_db(self) -> Self::Db {
        self.map(Into::into)
    }
}

/// Converts a timestamp for `.bind(..)`.
pub fn db_ts<T: IntoDbTimestamp>(value: T) -> T::Db {
    value.into_db()
}
