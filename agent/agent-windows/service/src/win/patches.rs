//! Windows Update through its own agent and the source the device is configured for, WSUS
//! included. Only software updates are handled; drivers are left to Windows and the operator.
//! Applications come from WinGet, in the context that installed them.

use std::{collections::HashMap, path::PathBuf};

use midas_agent_core::patches::{Installed, Searched, Updater, item};
use midas_protocol::patches::{
    Access, ItemResult, Kind, MAX_ARTICLES, MAX_MISSING, MAX_TITLE, Missing, Outcome, Restart,
    Source,
};
use uuid::Uuid;
use windows::{
    Win32::System::{
        Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UpdateAgent::{
            IUpdate, IUpdateCollection, IUpdateSession, InstallationRebootBehavior,
            OperationResultCode, UpdateCollection, UpdateSession, irbAlwaysRequiresReboot,
            irbCanRequestReboot, irbNeverReboots, orcSucceeded, orcSucceededWithErrors,
        },
    },
    core::{BSTR, Error, Result},
};

const CRITERIA: &str = "IsInstalled=0 and IsHidden=0 and Type='Software'";

/// What the configuration turned on.
pub struct Sources {
    pub windows: bool,
    /// Where WinGet is run from.
    pub applications: Option<PathBuf>,
}

/// COM for the length of one operation on its thread.
struct Com;

impl Com {
    fn new() -> Result<Self> {
        // SAFETY: balanced by the drop below on the same thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: the matching initialisation succeeded on this thread.
        unsafe { CoUninitialize() };
    }
}

fn session() -> Result<IUpdateSession> {
    // SAFETY: COM is initialised on this thread by every caller.
    unsafe {
        let session: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER)?;
        session.SetClientApplicationID(&BSTR::from("MIDAS"))?;
        Ok(session)
    }
}

fn offered(session: &IUpdateSession) -> Result<IUpdateCollection> {
    // SAFETY: calls on live interfaces of this thread's apartment.
    unsafe {
        let result = session
            .CreateUpdateSearcher()?
            .Search(&BSTR::from(CRITERIA))?;
        succeeded(result.ResultCode()?)?;
        result.Updates()
    }
}

fn succeeded(code: OperationResultCode) -> Result<()> {
    if code == orcSucceeded || code == orcSucceededWithErrors {
        Ok(())
    } else {
        Err(Error::from_hresult(windows::Win32::Foundation::E_FAIL))
    }
}

fn each(updates: &IUpdateCollection) -> Result<Vec<IUpdate>> {
    // SAFETY: indexes stay below the count of the live collection.
    unsafe {
        (0..updates.Count()?)
            .map(|index| updates.get_Item(index))
            .collect()
    }
}

fn identity(update: &IUpdate) -> Result<Option<(Uuid, i32)>> {
    // SAFETY: calls on a live interface.
    unsafe {
        let identity = update.Identity()?;
        let id = Uuid::parse_str(&identity.UpdateID()?.to_string()).ok();
        Ok(id.zip(Some(identity.RevisionNumber()?)))
    }
}

fn restart(behavior: InstallationRebootBehavior) -> Restart {
    if behavior == irbNeverReboots {
        Restart::Never
    } else if behavior == irbCanRequestReboot {
        Restart::Possible
    } else if behavior == irbAlwaysRequiresReboot {
        Restart::Always
    } else {
        Restart::Unknown
    }
}

fn plain(text: &str, longest: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(longest)
        .collect()
}

/// Whether the update waits for consent to its terms, and whether it may ask questions.
fn attended(update: &IUpdate) -> Result<(bool, bool)> {
    // SAFETY: calls on live interfaces.
    unsafe {
        Ok((
            !update.EulaAccepted()?.as_bool(),
            update
                .InstallationBehavior()?
                .CanRequestUserInput()?
                .as_bool(),
        ))
    }
}

fn missing(update: &IUpdate) -> Result<Option<Missing>> {
    let Some((id, revision)) = identity(update)? else {
        return Ok(None);
    };
    let (terms, interactive) = attended(update)?;
    // SAFETY: calls on live interfaces; the size is an integral DECIMAL without a scale.
    unsafe {
        let articles = update.KBArticleIDs()?;
        let numbers = (0..articles.Count()?.min(MAX_ARTICLES as i32))
            .map(|index| Ok(articles.get_Item(index)?.to_string()))
            .collect::<Result<Vec<_>>>()?;
        let size = update.MaxDownloadSize()?;
        Ok(Some(Missing {
            item: Some(item(id, revision)),
            title: plain(&update.Title()?.to_string(), MAX_TITLE),
            articles: numbers
                .into_iter()
                .filter(|number| {
                    (1..=10).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit())
                })
                .collect(),
            severity: plain(&update.MsrcSeverity()?.to_string().to_lowercase(), 16),
            bytes: size.Anonymous2.Lo64,
            restart: restart(update.InstallationBehavior()?.RebootBehavior()?) as i32,
            terms,
            interactive,
            ..Missing::default()
        }))
    }
}

fn search() -> Result<Vec<Missing>> {
    let _com = Com::new()?;
    let session = session()?;
    let mut found = Vec::new();
    for update in each(&offered(&session)?)?.iter().take(MAX_MISSING) {
        // One update with unreadable details does not hide the others.
        match missing(update) {
            Ok(Some(update)) => found.push(update),
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "an offered update could not be read"),
        }
    }
    Ok(found)
}

fn install(items: &[(Uuid, i32)]) -> Result<Installed> {
    let _com = Com::new()?;
    let session = session()?;
    let mut offers = HashMap::new();
    for update in each(&offered(&session)?)? {
        if let Some(identity) = identity(&update)? {
            offers.insert(identity, update);
        }
    }
    let result = |(id, revision): (Uuid, i32), outcome: Outcome, code: i32| ItemResult {
        item: Some(item(id, revision)),
        outcome: outcome as i32,
        code,
    };
    let mut results = Vec::new();
    let mut chosen = Vec::new();
    for wanted in items {
        match offers.get(wanted) {
            None => results.push(result(*wanted, Outcome::NotOffered, 0)),
            Some(update) => match attended(update)? {
                (true, _) => results.push(result(*wanted, Outcome::Terms, 0)),
                (_, true) => results.push(result(*wanted, Outcome::Interactive, 0)),
                _ => chosen.push((*wanted, update)),
            },
        }
    }
    if chosen.is_empty() {
        return Ok(Installed {
            results,
            restart: false,
        });
    }
    // SAFETY: calls on live interfaces of this thread's apartment.
    unsafe {
        let installer = session.CreateUpdateInstaller()?;
        if installer.RebootRequiredBeforeInstallation()?.as_bool() {
            results.extend(
                chosen
                    .iter()
                    .map(|(wanted, _)| result(*wanted, Outcome::RestartFirst, 0)),
            );
            return Ok(Installed {
                results,
                restart: true,
            });
        }
        let wanted: IUpdateCollection =
            CoCreateInstance(&UpdateCollection, None, CLSCTX_INPROC_SERVER)?;
        for (_, update) in &chosen {
            wanted.Add(*update)?;
        }
        let downloader = session.CreateUpdateDownloader()?;
        downloader.SetUpdates(&wanted)?;
        downloader.Download()?;
        // What did not arrive is left out, so it cannot spoil the rest.
        let ready: IUpdateCollection =
            CoCreateInstance(&UpdateCollection, None, CLSCTX_INPROC_SERVER)?;
        let mut order = Vec::new();
        for (wanted, update) in &chosen {
            if update.IsDownloaded()?.as_bool() {
                ready.Add(*update)?;
                order.push(*wanted);
            } else {
                results.push(result(*wanted, Outcome::Failed, 0));
            }
        }
        if order.is_empty() {
            return Ok(Installed {
                results,
                restart: false,
            });
        }
        installer.SetUpdates(&ready)?;
        let installed = installer.Install()?;
        for (index, wanted) in order.iter().enumerate() {
            let one = installed.GetUpdateResult(index as i32)?;
            let outcome = if succeeded(one.ResultCode()?).is_ok() {
                Outcome::Installed
            } else {
                Outcome::Failed
            };
            results.push(result(*wanted, outcome, one.HResult()?));
        }
        Ok(Installed {
            results,
            restart: installed.RebootRequired()?.as_bool(),
        })
    }
}

impl Updater for Sources {
    fn search(&self) -> Searched {
        let mut found = Searched::default();
        if self.windows {
            let (access, code) = match search() {
                Ok(missing) => {
                    found.missing = missing;
                    (Access::Available, 0)
                }
                Err(error) => (Access::Failed, error.code().0),
            };
            found.sources.push(Source {
                kind: Kind::Windows as i32,
                access: access as i32,
                code,
            });
        }
        if let Some(root) = &self.applications {
            for (kind, listed) in super::applications::both(root) {
                found.sources.push(Source {
                    kind: kind as i32,
                    access: listed.access as i32,
                    code: listed.code,
                });
                found
                    .missing
                    .extend(listed.found.iter().map(|one| one.missing(kind)));
            }
        }
        found
    }

    fn install(&self, items: &[(Uuid, i32)]) -> std::result::Result<Installed, i32> {
        // Application ids are derived, not Windows Update's own, and carry no revision.
        let (applications, updates): (Vec<_>, Vec<_>) = items
            .iter()
            .copied()
            .partition(|(id, _)| id.get_version_num() == 8);
        let mut installed = Installed {
            results: Vec::new(),
            restart: false,
        };
        let mut failure = None;
        if self.windows && !updates.is_empty() {
            match install(&updates) {
                Ok(done) => installed = done,
                Err(error) => failure = Some(error.code().0),
            }
        }
        if let Some(root) = &self.applications
            && !applications.is_empty()
        {
            let done = super::applications::update(root, &applications);
            installed.results.extend(done.results);
            installed.restart |= done.restart;
        }
        match failure {
            // The applications' results count, even when Windows Update failed as a whole.
            Some(code) if installed.results.is_empty() => Err(code),
            Some(code) => {
                installed
                    .results
                    .extend(updates.iter().map(|(id, revision)| ItemResult {
                        item: Some(item(*id, *revision)),
                        outcome: Outcome::Failed as i32,
                        code,
                    }));
                Ok(installed)
            }
            None => Ok(installed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Neither `search` nor `install` is called in a test: one goes to the network, the other
    // changes the machine.

    #[test]
    fn texts_are_bounded_and_restarts_named() {
        assert_eq!(plain("a\u{7}bc", 2), "ab");
        assert_eq!(restart(irbNeverReboots), Restart::Never);
        assert_eq!(restart(irbAlwaysRequiresReboot), Restart::Always);
        assert_eq!(restart(InstallationRebootBehavior(9)), Restart::Unknown);
    }
}
