// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/pbix/src/fresh.rs
//! A `DataModel` built from scratch: the model of a new project, a PBIT or a PBIP without
//! `.pbi/cache.abf`, written as a PBIX `DataModel` part.
//!
//! [`empty_data_model_at`] writes the image of a brand-new database holding only the model-level
//! part of the model (`Model` row, query groups, shared expressions) in the backup layout the
//! engine uses for a database it has just created ([`crate::abf::new_backup`]), XPress9-framed
//! like Desktop's `DataModel`. Everything else (tables with their VertiPaq data, columns,
//! measures, relationships, hierarchies, roles, cultures, perspectives, annotations) is then
//! added by the [`DataModelEditor`] as if the user had added it to an empty file:
//! [`build_data_model_at`] does both steps.

use serde_json::Value;

use super::{DataModelEditor, DataModelError as Error, StructuralData, structural};
use crate::abf::{AbfArchive, DEFAULT_SERVER_ROOT, NewBackup, database_key, new_backup};
use crate::metadata::write::locale::{civil_from_days, lcid};
use crate::metadata::write::model::SemanticModel;
use crate::metadata::write::sqlite::set_partition_queries_at as set_queries;
use crate::metadata::write::{DEFAULT_MODEL_NAME, filetime_now, input_model};
use crate::xpress9::{
    DataModelFormat, FramingPlan, Limits, compress_datamodel, decompress_datamodel, detect_format,
};

/// The engine's database language when the model's culture is not known (en-US).
const DEFAULT_LANGUAGE: u32 = 1033;

/// The compatibility level Power BI Desktop gives a new model.
const NEW_MODEL_COMPATIBILITY_LEVEL: u32 = 1606;

/// An empty `DataModel` part for `model` (a TMSL `model` or database object), stamped with the
/// current time. See [`empty_data_model_at`].
pub fn empty_data_model(model: &Value) -> Result<Vec<u8>, Error> {
    empty_data_model_at(model, filetime_now()?)
}

/// An empty `DataModel` part for `model` (see the module documentation). `now`: Windows
/// FILETIME ticks used for every time stamp and as the seed of every generated identifier and
/// of the database key, so the output is reproducible. The database `name` and
/// `compatibilityLevel` (default 1606, what Desktop gives a new model) go into the database
/// object.
pub fn empty_data_model_at(model: &Value, now: i64) -> Result<Vec<u8>, Error> {
    empty_part(&input_model(model, Some(DEFAULT_MODEL_NAME))?, now)
}

fn empty_part(model: &SemanticModel, now: i64) -> Result<Vec<u8>, Error> {
    let sqlitedb = crate::metadata::write::fresh::fresh_sqlitedb_at(model, now)?;
    let seed = seed_of(model, now);
    let database_id = model
        .database_extra
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| is_database_id(id))
        .map_or_else(|| guid(seed, false), str::to_owned);
    let object_id = guid(seed ^ 0x5DB0_0B1E, true);
    let backup_id = guid(seed ^ 0xBAC0_0F17, true);
    let unique_id = guid(seed ^ 0x0E1D_0E1D, true);
    let language = language_of(model.culture.as_deref());
    let key = database_key(seed ^ 0x0C0F_FEE5);
    let level = model
        .compatibility_level
        .unwrap_or(NEW_MODEL_COMPATIBILITY_LEVEL);
    let time = timestamp(now);
    let name = if model.name.trim().is_empty() {
        database_id.clone()
    } else {
        model.name.clone()
    };
    let xml = database_xml(&DatabaseXml {
        name: &name,
        id: &database_id,
        object_id: &object_id,
        unique_id: &unique_id,
        time: &time,
        language,
        compatibility_level: level,
    });
    let file_time = u64::try_from(now).map_err(|_| structural("clock before 1601"))?;
    let abf = new_backup(&NewBackup {
        database_id: &database_id,
        server_root: DEFAULT_SERVER_ROOT,
        database_xml: xml.as_bytes(),
        object_version: 1,
        object_id: &object_id,
        crypt_key: Some(&key),
        metadata_sqlitedb: &sqlitedb,
        language,
        file_time,
        backup_id: &backup_id,
        encrypted_passwords: true,
    })?;
    Ok(compress_datamodel(&abf, &FramingPlan::new())?)
}

/// The `DataModel` of `model` built from scratch, stamped with the current time. See
/// [`build_data_model_at`].
pub fn build_data_model(model: &Value, data: &StructuralData) -> Result<Vec<u8>, Error> {
    build_data_model_at(model, data, filetime_now()?)
}

/// The `DataModel` of `model` (a TMSL `model` or database object) built from scratch:
/// [`empty_data_model_at`], then every table, column, relationship and the rest of the model
/// written by the [`DataModelEditor`] with the values in `data` (one
/// [`TableValues`](super::TableValues) per table, calculated tables and columns included; a
/// table without partitions or rows gets an empty [`TableValues`] or none). `now`: Windows
/// FILETIME ticks; the same inputs give the same bytes.
pub fn build_data_model_at(
    model: &Value,
    data: &StructuralData,
    now: i64,
) -> Result<Vec<u8>, Error> {
    let model = input_model(model, Some(DEFAULT_MODEL_NAME))?;
    let empty = empty_part(&model, now)?;
    let editor = DataModelEditor::open(&empty, &Limits::DEFAULT)?;
    editor.write_model(&model, data, &[], &[], now)
}

/// [`set_partition_queries_at`] stamped with the current time.
pub fn set_partition_queries(part: &[u8], queries: &[(String, String)]) -> Result<Vec<u8>, Error> {
    set_partition_queries_at(part, queries, filetime_now()?)
}

/// Sets the M query (`QueryDefinition`) of the partitions of the named tables in a `DataModel`
/// part, nothing else: a table written without rows from a stand-in empty source gets its real
/// source back, so Desktop runs it on the next refresh. `queries`: (table name, query); an
/// unknown table is refused. The part keeps its framing (compressed or not).
pub fn set_partition_queries_at(
    part: &[u8],
    queries: &[(String, String)],
    now: i64,
) -> Result<Vec<u8>, Error> {
    let compressed = match detect_format(part) {
        Some(DataModelFormat::Uncompressed) => false,
        Some(_) => true,
        None => return Err(Error::NotDataModel),
    };
    let abf = if compressed {
        decompress_datamodel(part, &Limits::DEFAULT)?
    } else {
        part.to_vec()
    };
    let archive = AbfArchive::parse(abf)?;
    let file = archive.metadata_file().ok_or(Error::NoMetadata)?;
    let sqlitedb = archive.read_file(file)?;
    let new_sqlitedb = set_queries(&sqlitedb, queries, now)?;
    let mut writer = archive.to_writer()?;
    writer.replace_metadata_sqlitedb(new_sqlitedb)?;
    let new_abf = writer.finish()?;
    if !compressed {
        return Ok(new_abf);
    }
    Ok(compress_datamodel(&new_abf, &FramingPlan::new())?)
}

struct DatabaseXml<'a> {
    name: &'a str,
    id: &'a str,
    object_id: &'a str,
    unique_id: &'a str,
    time: &'a str,
    language: u32,
    compatibility_level: u32,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The database object document (`<id>.1.db.xml`): the ASSL `Load` of a tabular database as the
/// engine writes it for a new database (the database key file listed in `DataFileList`, no
/// stored impersonation password). See `FORMAT-NOTES.md` §4.5.
fn database_xml(d: &DatabaseXml<'_>) -> String {
    format!(
        "<Load xmlns=\"http://schemas.microsoft.com/analysisservices/2003/engine\" \
         xmlns:ddl200=\"http://schemas.microsoft.com/analysisservices/2010/engine/200\" \
         xmlns:ddl200_200=\"http://schemas.microsoft.com/analysisservices/2010/engine/200/200\" \
         xmlns:ddl400=\"http://schemas.microsoft.com/analysisservices/2012/engine/400\" \
         xmlns:ddl500_500=\"http://schemas.microsoft.com/analysisservices/2013/engine/500/500\" \
         xmlns:ddl800=\"http://schemas.microsoft.com/analysisservices/2018/engine/800\" \
         xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
         <ObjectDefinition><Database><Name>{name}</Name><ID>{id}</ID>\
         <CreatedTimestamp>{time}</CreatedTimestamp><LastSchemaUpdate>{time}</LastSchemaUpdate>\
         <ObjectVersion>1</ObjectVersion><ObjectID>{object_id}</ObjectID><Ordinal>0</Ordinal>\
         <PersistLocation>0</PersistLocation><System>false</System><DataFileList>0.CryptKey.bin</DataFileList><Description/>\
         <ddl800:DbUniqueId>{unique_id}</ddl800:DbUniqueId><AggregationPrefix/>\
         <Language>{language}</Language><Collation/>\
         <ddl400:DefaultCollationVersion>100</ddl400:DefaultCollationVersion><Visible>true</Visible>\
         <MasterDataSourceID/><ProcessingPriority>0</ProcessingPriority>\
         <ddl200_200:StorageEngineUsed valuens=\"ddl500_500\">TabularMetadata</ddl200_200:StorageEngineUsed>\
         <ddl200:CompatibilityLevel>{level}</ddl200:CompatibilityLevel><Translations/>\
         <DataSourceImpersonationInfo><ImpersonationMode>Default</ImpersonationMode><Account/>\
         </DataSourceImpersonationInfo><DataVersion>0</DataVersion></Database></ObjectDefinition></Load>",
        name = escape(d.name),
        id = escape(d.id),
        object_id = d.object_id,
        unique_id = d.unique_id,
        time = d.time,
        language = d.language,
        level = d.compatibility_level,
    )
}

/// The LCID of a culture name for the database language; 1033 when unknown.
fn language_of(culture: Option<&str>) -> u32 {
    culture.and_then(lcid).unwrap_or(DEFAULT_LANGUAGE)
}

/// A database ID kept from the model (Desktop's are GUIDs): short and path-safe, as the backup
/// names its folder after it.
fn is_database_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A seed from the database name and the clock: the same inputs give the same IDs.
fn seed_of(model: &SemanticModel, now: i64) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in model.name.bytes().chain(now.to_le_bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn splitmix(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A version-4-shaped GUID from `seed`.
fn guid(seed: u64, upper: bool) -> String {
    let a = splitmix(seed);
    let b = splitmix(a);
    let s = format!(
        "{:08x}-{:04x}-4{:03x}-{:x}{:03x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        8 | ((b >> 62) & 3),
        (b >> 48) & 0xfff,
        b & 0xffff_ffff_ffff
    );
    if upper { s.to_uppercase() } else { s }
}

/// FILETIME ticks as the `xs:dateTime` text of the database object (UTC, no zone).
fn timestamp(filetime: i64) -> String {
    let secs = filetime
        .div_euclid(10_000_000)
        .saturating_sub(11_644_473_600);
    let frac = filetime.rem_euclid(10_000_000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let mut text = format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
        rem / 3600,
        (rem / 60) % 60,
        rem % 60
    );
    if frac != 0 {
        let f = format!("{frac:07}");
        text.push('.');
        text.push_str(f.trim_end_matches('0'));
    }
    text
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;
    use crate::abf::open_pbix_datamodel;
    use crate::metadata::write::read_tmsl;

    const NOW: i64 = 134_364_379_681_883_581;

    #[test]
    fn timestamps_and_ids() {
        assert_eq!(timestamp(NOW), "2026-10-14T07:52:48.1883581");
        assert_eq!(timestamp(116_444_736_000_000_000), "1970-01-01T00:00:00");
        let g = guid(42, false);
        assert_eq!(g.len(), 36);
        assert_eq!(g.as_bytes()[14], b'4');
        assert_eq!(guid(42, false), g);
        assert_ne!(guid(43, false), g);
        assert_eq!(language_of(Some("fr-fr")), 1036);
        assert_eq!(language_of(None), 1033);
    }

    #[test]
    fn empty_model_reads_back() {
        let m = serde_json::json!({
            "name": "Sales & Co",
            "model": {
                "culture": "en-US",
                "defaultPowerBIDataSourceVersion": "powerBI_V3"
            }
        });
        let part = empty_data_model_at(&m, NOW).unwrap();
        // Reproducible.
        assert_eq!(empty_data_model_at(&m, NOW).unwrap(), part);
        let archive = open_pbix_datamodel(&part, &Limits::DEFAULT).unwrap();
        let sqlitedb = archive.read_file(archive.metadata_file().unwrap()).unwrap();
        let back = read_tmsl(&sqlitedb).unwrap();
        assert!(
            back.get("tables")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty),
            "{back}"
        );
        assert_eq!(back["culture"], "en-US");
        assert_eq!(back["defaultPowerBIDataSourceVersion"], "powerBI_V3");
        let xml = archive
            .files()
            .iter()
            .find(|f| f.logical_path.ends_with(".db.xml"))
            .map(|f| archive.read_file(f).unwrap())
            .unwrap();
        let xml = std::str::from_utf8(&xml).unwrap();
        assert!(xml.contains("<Name>Sales &amp; Co</Name>"), "{xml}");
        assert!(xml.contains("<ddl200:CompatibilityLevel>1606<"), "{xml}");
    }
}
