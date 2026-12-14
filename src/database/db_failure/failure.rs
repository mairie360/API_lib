/// What a database failure means for the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbFailure {
    /// A unique constraint refused the write: `409`.
    Conflict,
    /// No row matched, or a foreign key points to a row that does not exist: `404`.
    NotFound,
    /// Postgres refused a value of the request (data exception, check constraint): `400`.
    Invalid,
    /// Postgres cannot be reached right now: `503`.
    Unavailable,
    /// Anything else (mapping bug, Redis, unexpected SQL error): `500`.
    Internal,
}
