//! The permission Windows wants for counting the frames of a game, given to the user's account once and for all:
//! membership of "Performance Log Users". Unlike PulseTray started again as administrator (admin.rs) it lasts, and it makes
//! nobody an administrator. Windows asks once; then a PulseTray of its own (`--allow-fps <account>`) adds the account to the
//! group and ends. An account's groups are read when it signs in, so it counts from the next sign-in on.

use crate::admin;
use serde::Serialize;
use std::time::Duration;
use windows::Win32::Foundation::{ERROR_INVALID_PARAMETER, ERROR_MEMBER_IN_ALIAS, ERROR_NONE_MAPPED, ERROR_SUCCESS, HLOCAL, LocalFree, WIN32_ERROR};
use windows::Win32::NetworkManagement::NetManagement::{
    LOCALGROUP_MEMBERS_INFO_0, MAX_PREFERRED_LENGTH, NetApiBufferFree, NetLocalGroupAddMembers, NetLocalGroupGetMembers,
};
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW};
use windows::Win32::Security::{
    CheckTokenMembership, CreateWellKnownSid, EqualSid, LookupAccountSidW, PSID, SID_NAME_USE, SidTypeUser, WinBuiltinPerfLoggingUsersSid,
};
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};

const SWITCH: &str = "--allow-fps";

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// This sign-in has the permission: what Windows refuses then has another reason.
    Has,
    /// The account has it from the next sign-in on.
    Soon,
    /// It can be asked for.
    Ask,
}

/// The elevated step: `pulsetray.exe --allow-fps S-1-5-…`. Its exit code is Windows' error, 0 when the account is in the
/// group. Nothing of the app runs in it.
pub fn from_env() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [switch, rest @ ..] = &args[..] else { return None };
    if switch != SWITCH {
        return None;
    }
    // Before Windows' library for accounts is loaded (build.rs leaves it until the first call): the ones it needs in turn
    // come from Windows' folder as well, not from the one PulseTray lies in.
    // SAFETY: concerns only this short process.
    if let Err(e) = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } {
        return Some(e.code().0);
    }
    Some(match rest {
        [account] => add(account).0 as i32,
        _ => ERROR_INVALID_PARAMETER.0 as i32,
    })
}

pub fn state() -> Access {
    if admin::rights() == admin::Rights::Admin {
        return Access::Has; // whoever runs as administrator may
    }
    let group = Group::new();
    let mut member = BOOL(0);
    // SAFETY: a SID that lives as long as the call; no token = our own.
    if unsafe { CheckTokenMembership(None, group.sid(), &mut member) }.is_ok() && member.as_bool() {
        return Access::Has;
    }
    match admin::user_sid().and_then(|user| Some(group.has(&Sid::parse(&user)?))) {
        Some(true) => Access::Soon,
        _ => Access::Ask,
    }
}

/// Windows asks; on "Yes" the account gets the permission. "declined" when the answer was no.
pub fn allow(owner: isize, around_prompt: &dyn Fn(bool)) -> Result<(), String> {
    let user = admin::user_sid().ok_or("the account is not known")?;
    let code = admin::elevated(&[SWITCH.into(), user], owner, around_prompt, Some(Duration::from_secs(60)))?;
    // whatever it says (or when it is slow): the account is in the group or it is not
    if state() == Access::Ask { Err(format!("not added, code {code:?}")) } else { Ok(()) }
}

/// Only a person's account, never a group ("Everyone").
fn add(account: &str) -> WIN32_ERROR {
    let Some(sid) = Sid::parse(account) else { return ERROR_INVALID_PARAMETER };
    match name_of(sid.0) {
        Some((_, kind)) if kind == SidTypeUser => {}
        Some(_) => return ERROR_INVALID_PARAMETER,
        None => return ERROR_NONE_MAPPED,
    }
    let Some(name) = Group::new().name() else { return ERROR_NONE_MAPPED };
    let member = LOCALGROUP_MEMBERS_INFO_0 { lgrmi0_sid: sid.0 };
    // SAFETY: one entry of level 0, alive until the call returns.
    match WIN32_ERROR(unsafe { NetLocalGroupAddMembers(PCWSTR::null(), &name, 0, (&raw const member).cast(), 1) }) {
        ERROR_MEMBER_IN_ALIAS => ERROR_SUCCESS,
        done => done,
    }
}

/// A SID made from its text; Windows gave us the memory.
struct Sid(PSID);

impl Sid {
    fn parse(text: &str) -> Option<Self> {
        let mut sid = PSID::default();
        // SAFETY: the text lives until the call returns; freed in `drop`.
        unsafe { ConvertStringSidToSidW(&HSTRING::from(text), &mut sid) }.ok()?;
        Some(Self(sid))
    }
}

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: as documented for ConvertStringSidToSidW.
        let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// "Performance Log Users", which has another name in every language of Windows.
struct Group([u32; 17]); // SECURITY_MAX_SID_SIZE, aligned

impl Group {
    fn new() -> Self {
        let mut g = Self([0; 17]);
        let mut len = size_of_val(&g.0) as u32;
        // SAFETY: room for the largest SID there is.
        unsafe { CreateWellKnownSid(WinBuiltinPerfLoggingUsersSid, None, Some(PSID(g.0.as_mut_ptr().cast())), &mut len) }.expect("a SID Windows knows");
        g
    }

    fn sid(&self) -> PSID {
        PSID(self.0.as_ptr().cast_mut().cast())
    }

    fn name(&self) -> Option<HSTRING> {
        name_of(self.sid()).map(|(name, _)| name)
    }

    fn has(&self, user: &Sid) -> bool {
        let Some(name) = self.name() else { return false };
        let (mut list, mut read, mut all) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
        // SAFETY: Windows gives `read` entries of level 0, which are freed below.
        unsafe {
            let got = NetLocalGroupGetMembers(PCWSTR::null(), &name, 0, &mut list, MAX_PREFERRED_LENGTH, &mut read, &mut all, None);
            if list.is_null() {
                return false;
            }
            let members = std::slice::from_raw_parts(list.cast::<LOCALGROUP_MEMBERS_INFO_0>(), if got == 0 { read as usize } else { 0 });
            let found = members.iter().any(|m| EqualSid(m.lgrmi0_sid, user.0).is_ok());
            NetApiBufferFree(Some(list.cast()));
            found
        }
    }
}

fn name_of(sid: PSID) -> Option<(HSTRING, SID_NAME_USE)> {
    let (mut name, mut domain, mut kind) = ([0u16; 257], [0u16; 257], SID_NAME_USE::default());
    let (mut n, mut d) = (name.len() as u32, domain.len() as u32);
    // SAFETY: both buffers go with their sizes.
    unsafe { LookupAccountSidW(PCWSTR::null(), sid, Some(PWSTR(name.as_mut_ptr())), &mut n, Some(PWSTR(domain.as_mut_ptr())), &mut d, &mut kind) }.ok()?;
    Some((HSTRING::from_wide(&name[..n as usize]), kind))
}

/// A SID as text.
pub fn text_of(sid: PSID) -> Option<String> {
    let mut text = PWSTR::null();
    // SAFETY: the text is Windows' memory, given back after it was copied.
    unsafe {
        ConvertSidToStringSidW(sid, &mut text).ok()?;
        let s = text.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_group_has_a_name_in_every_language() {
        let g = Group::new();
        assert_eq!(text_of(g.sid()).unwrap(), "S-1-5-32-559");
        assert!(!g.name().unwrap().is_empty());
    }

    #[test]
    fn only_a_persons_account_is_added() {
        assert_eq!(add("Everyone"), ERROR_INVALID_PARAMETER, "not a SID");
        assert_eq!(add("S-1-1-0"), ERROR_INVALID_PARAMETER, "Everyone");
        assert_eq!(add("S-1-5-32-545"), ERROR_INVALID_PARAMETER, "Users");
        assert_eq!(add("S-1-5-21-1-2-3-1001"), ERROR_NONE_MAPPED, "nobody");
    }

    /// Without administrator rights Windows refuses, and nothing changes.
    #[test]
    fn an_ordinary_program_cannot_give_it() {
        if admin::rights() == admin::Rights::Admin {
            return; // (it would really be given)
        }
        let before = state();
        let code = add(&admin::user_sid().unwrap());
        assert!(code == windows::Win32::Foundation::ERROR_ACCESS_DENIED || (before != Access::Ask && code == ERROR_SUCCESS), "{code:?}");
        assert_eq!(state(), before);
    }

    #[test]
    fn the_answer_fits_this_sign_in() {
        let user = admin::user_sid().unwrap();
        assert!(user.starts_with("S-1-"), "{user}");
        let member = Group::new().has(&Sid::parse(&user).unwrap());
        // (the token can have it through another group of the account)
        assert!(state() != Access::Soon || member);
        assert!(state() != Access::Ask || !member);
        assert_eq!(serde_json::to_string(&Access::Soon).unwrap(), "\"soon\"");
    }

    #[test]
    fn the_app_itself_is_not_the_step() {
        assert_eq!(from_env(), None);
    }
}
