//! Seerr's permissions: one number per user, one bit per permission.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i64)]
pub enum Permission {
    None = 0,
    Admin = 2,
    ManageSettings = 4,
    ManageUsers = 8,
    ManageRequests = 16,
    Request = 32,
    Vote = 64,
    AutoApprove = 128,
    AutoApproveMovie = 256,
    AutoApproveTv = 512,
    Request4k = 1024,
    Request4kMovie = 2048,
    Request4kTv = 4096,
    RequestAdvanced = 8192,
    RequestView = 16384,
    AutoApprove4k = 32768,
    AutoApprove4kMovie = 65536,
    AutoApprove4kTv = 131072,
    RequestMovie = 262144,
    RequestTv = 524288,
    ManageIssues = 1048576,
    ViewIssues = 2097152,
    CreateIssues = 4194304,
    AutoRequest = 8388608,
    AutoRequestMovie = 16777216,
    AutoRequestTv = 33554432,
    RecentView = 67108864,
    WatchlistView = 134217728,
    ManageBlocklist = 268435456,
    RequestBook = 536870912,
    ViewBlocklist = 1073741824,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    And,
    Or,
}

/// Seerr's hasPermission: admins may do everything, nothing to check is allowed
pub fn has(permissions: &[Permission], value: i64, check: Check) -> bool {
    let bits: Vec<i64> = permissions.iter().map(|p| *p as i64).collect();
    if bits.iter().all(|b| *b == 0) {
        return true;
    }
    if value & Permission::Admin as i64 != 0 {
        return true;
    }
    match check {
        Check::And => bits.iter().all(|b| value & b != 0),
        Check::Or => bits.iter().any(|b| value & b != 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_seerr() {
        assert!(has(&[Permission::None], 0, Check::And));
        assert!(has(&[Permission::ManageUsers], 2, Check::And));
        assert!(has(&[Permission::Request], 32, Check::And));
        assert!(!has(
            &[Permission::Request, Permission::Vote],
            32,
            Check::And
        ));
        assert!(has(&[Permission::Request, Permission::Vote], 32, Check::Or));
        assert!(!has(&[Permission::ManageSettings], 32, Check::Or));
    }
}
