//! When a customer leaves: everything the database has of them, handed over and then deleted.

use std::io::BufRead;

use uuid::Uuid;

use super::{Access, Layout, Result, files, postgres, step, system};

/// Where every table with rows of a customer is found; new ones are covered by themselves.
pub const TABLES: &str = "SELECT c.relname FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace JOIN pg_attribute a ON a.attrelid = c.oid AND a.attname = 'tenant_id' AND NOT a.attisdropped WHERE n.nspname = 'midas' AND c.relkind IN ('r', 'p') AND NOT c.relispartition AND c.relname <> 'platform_audit' ORDER BY c.relname";
/// Of no use to anybody but a thief.
const SECRET_TABLES: [&str; 3] = [
    "enrollment_tokens",
    "enrollment_requests",
    "agent_credentials",
];
const SECRET_COLUMNS: [&str; 1] = ["sealed"];

pub struct Customer {
    pub id: Uuid,
    pub name: String,
    pub devices: u64,
}

fn listed(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// One JSON object a line: the table and the row.
pub fn export_sql(tenant: Uuid, table: &str) -> String {
    let hidden: String = SECRET_COLUMNS
        .iter()
        .map(|column| format!(" - '{column}'"))
        .collect();
    format!(
        "SELECT json_build_object('table', '{table}', 'row', to_jsonb(t){hidden})::text FROM midas.{table} t WHERE t.{key} = '{tenant}';\n",
        key = if table == "tenants" {
            "id"
        } else {
            "tenant_id"
        },
    )
}

/// Who the numbers in the customer's log and rights are; nothing else about those people.
pub fn people_sql(tenant: Uuid) -> String {
    format!(
        "SELECT json_build_object('table', 'operators', 'row', json_build_object('id', o.id, 'display_name', o.display_name))::text FROM midas.operators o WHERE o.id IN (SELECT operator_id FROM midas.tenant_memberships WHERE tenant_id = '{tenant}' UNION SELECT actor_operator_id FROM midas.tenant_audit WHERE tenant_id = '{tenant}' UNION SELECT subject_operator_id FROM midas.tenant_audit WHERE tenant_id = '{tenant}');"
    )
}

/// All or nothing. The rows refer to each other and the audit log refuses deletions, so both
/// checks rest for this one transaction, which only the database's own administrator can do.
pub fn delete_sql(tenant: Uuid, tables: &[String]) -> String {
    let mut sql = format!(
        "BEGIN;
CREATE TEMPORARY TABLE leaving ON COMMIT DROP AS SELECT count(*) AS entries,
    coalesce((SELECT encode(hash, 'hex') FROM midas.tenant_audit WHERE tenant_id = '{tenant}' ORDER BY sequence DESC LIMIT 1), '') AS head
    FROM midas.tenant_audit WHERE tenant_id = '{tenant}';
SET LOCAL session_replication_role = replica;\n"
    );
    for table in tables {
        sql.push_str(&format!(
            "DELETE FROM midas.{table} WHERE tenant_id = '{tenant}';\n"
        ));
    }
    sql.push_str(&format!(
        "DELETE FROM midas.tenants WHERE id = '{tenant}';
SET LOCAL session_replication_role = origin;
INSERT INTO midas.platform_audit (tenant_id, action, outcome, details)
    SELECT '{tenant}', 'tenant.delete', 'success', jsonb_build_object('entries', entries, 'head', head) FROM leaving;
COMMIT;\n"
    ));
    sql
}

/// What the server keeps of a customer outside the database. All are tried, whatever stays.
fn delete_files(state: &std::path::Path, tenant: Uuid) -> Result<()> {
    let mut stayed = Vec::new();
    for kind in ["packages", "recordings"] {
        let folder = state.join(kind).join(tenant.to_string());
        match std::fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                stayed.push(format!("{} stayed: {error}", folder.display()));
            }
            _ => {}
        }
    }
    match stayed.is_empty() {
        true => Ok(()),
        false => Err(stayed.join("; ")),
    }
}

impl Layout {
    pub fn customers(&self) -> Result<Vec<Customer>> {
        system::supported()?;
        let settings = self.read_settings()?;
        let rows = self.cluster(&settings).sql(
            "midas",
            "SELECT t.id || ' ' || (SELECT count(*) FROM midas.devices d WHERE d.tenant_id = t.id) || ' ' || regexp_replace(t.name, '[[:cntrl:]]', ' ', 'g') FROM midas.tenants t ORDER BY lower(t.name), t.id;",
        )?;
        rows.lines()
            .map(|line| {
                let mut parts = line.splitn(3, ' ');
                let mut next = || parts.next().ok_or("the customers could not be read");
                Ok(Customer {
                    id: next()?.parse().map_err(|_| "a customer has no number")?,
                    devices: next()?.parse().unwrap_or_default(),
                    name: next()?.to_owned(),
                })
            })
            .collect()
    }

    pub(super) fn customer(&self, id: Uuid) -> Result<Customer> {
        let found = self.customers()?.into_iter().find(|one| one.id == id);
        found.ok_or_else(|| format!("there is no customer {id}"))
    }

    fn customer_tables(&self) -> Result<Vec<String>> {
        let settings = self.read_settings()?;
        let tables = self
            .cluster(&settings)
            .sql("midas", &format!("{TABLES};"))?;
        let tables: Vec<String> = tables.lines().map(Into::into).collect();
        match !tables.is_empty() && tables.iter().all(|table| listed(table)) {
            true => Ok(tables),
            false => Err("the tables could not be read".into()),
        }
    }

    /// Writes everything of a customer into a new file only administrators can read.
    pub fn export_customer(&self, id: Uuid, output: &std::path::Path) -> Result<u64> {
        let customer = self.customer(id)?;
        let settings = self.read_settings()?;
        let cluster = self.cluster(&settings);
        let failed = |error: std::io::Error| format!("{}: {error}", output.display());
        let tables = self.customer_tables()?;
        let mut queries = vec![export_sql(id, "tenants"), people_sql(id)];
        queries.extend(
            tables
                .iter()
                .filter(|table| !SECRET_TABLES.contains(&table.as_str()))
                .map(|table| export_sql(id, table)),
        );
        let file = files::private(output).map_err(failed)?;
        let written = system::permit(output, false, Access::Administrators).and_then(|()| {
            for query in &queries {
                cluster.rows(query, &file)?;
            }
            file.sync_all().map_err(failed)
        });
        drop(file);
        if let Err(error) = written {
            // Half of it could pass for the whole.
            let _ = std::fs::remove_file(output);
            return Err(error);
        }
        let file = std::fs::File::open(output).map_err(failed)?;
        let rows = std::io::BufReader::new(file).split(b'\n').count() as u64;
        step(&format!("{}: {rows} entries", customer.name));
        Ok(rows)
    }

    /// Deletes a customer for good. The exact name shows that the right one is meant.
    pub fn delete_customer(&self, id: Uuid, name: &str) -> Result<()> {
        let customer = self.customer(id)?;
        if customer.name != name {
            return Err(format!(
                "{id} is called {}; nothing was deleted",
                postgres::literal(&customer.name, 200)
            ));
        }
        let settings = self.read_settings()?;
        let sql = delete_sql(id, &self.customer_tables()?);
        // No agent of the customer may write anything while its rows go.
        system::stop(system::SERVER)?;
        let deleted = self.cluster(&settings).sql("midas", &sql);
        let removed = deleted.and_then(|_| delete_files(&self.state, id));
        system::restart(system::SERVER)?;
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installers_and_films_go_with_their_customer_only() {
        let state = std::env::temp_dir().join(format!("midas-leaving-{}", Uuid::new_v4()));
        let [leaving, staying] = [Uuid::from_u128(1), Uuid::from_u128(2)];
        for tenant in [leaving, staying] {
            for kind in ["packages", "recordings"] {
                let folder = state.join(kind).join(tenant.to_string()).join("one");
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(folder.join("000.sealed"), b"x").unwrap();
            }
        }
        delete_files(&state, leaving).unwrap();
        delete_files(&state, leaving).unwrap();
        for kind in ["packages", "recordings"] {
            assert!(!state.join(kind).join(leaving.to_string()).exists());
            let left = state.join(kind).join(staying.to_string()).join("one");
            assert!(left.join("000.sealed").exists());
        }
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn a_deletion_names_one_customer_everywhere_and_is_whole() {
        let id = Uuid::from_u128(7);
        let sql = delete_sql(id, &["devices".into(), "tenant_audit".into()]);
        assert!(sql.starts_with("BEGIN;\n") && sql.ends_with("COMMIT;\n"));
        let deletions: Vec<_> = sql.lines().filter(|line| line.contains("DELETE")).collect();
        assert_eq!(deletions.len(), 3);
        assert!(deletions.iter().all(|line| line.contains(&id.to_string())));
        // The entry about it is made with the log's own rules in force again.
        assert!(sql.find("role = origin").unwrap() < sql.find("INSERT INTO").unwrap());
        assert!(export_sql(id, "alert_channels").contains(" - 'sealed'"));
        assert!(export_sql(id, "tenants").contains("t.id = "));
        assert!(listed("script_runs") && !listed("x; DROP") && !listed(""));
    }
}
