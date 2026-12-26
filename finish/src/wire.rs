//! Fixed v1 messages. One type byte, followed by little-endian u64 words.
//! Evidence is a byte and a revision word (zero except for confirmation).
//! An Order stores its one stream only once. No padding or native layout.
//! Each encoder takes a caller-owned buffer of exactly the stated size.
use super::*;

const DRAFT: u8 = 0x11;
const TICKET: u8 = 0x12;
const ORDER: u8 = 0x13;
const ANSWER: u8 = 0x14;
const RECOVERY: u8 = 0x15;
const REPORT: u8 = 0x16;

fn put(bytes: &mut [u8], at: usize, value: u64) -> Result<(), Error> {
    let Some(tail) = bytes.get_mut(at..) else { return Err(Error::Invalid) };
    let Some(word) = tail.first_chunk_mut::<8>() else { return Err(Error::Invalid) };
    *word = value.to_le_bytes();
    Ok(())
}

fn get(bytes: &[u8], at: usize) -> Result<u64, Error> {
    let Some(tail) = bytes.get(at..) else { return Err(Error::Invalid) };
    let Some(word) = tail.first_chunk::<8>() else { return Err(Error::Invalid) };
    Ok(u64::from_le_bytes(*word))
}

fn positive(bytes: &[u8], at: usize) -> Result<u64, Error> {
    let n = get(bytes, at)?;
    if n == 0 {
        return Err(Error::Invalid);
    }
    Ok(n)
}

fn header(bytes: &mut [u8], size: usize, tag: u8, first: u64, second: u64) -> Result<(), Error> {
    if bytes.len() != size {
        return Err(Error::Invalid);
    }
    let Some(t) = bytes.first_mut() else { return Err(Error::Invalid) };
    *t = tag;
    put(bytes, 1, first)?;
    put(bytes, 9, second)
}

fn fields(bytes: &[u8], size: usize, tag: u8) -> Result<(u64, u64), Error> {
    let Some(t) = bytes.first() else { return Err(Error::Invalid) };
    if bytes.len() != size || *t != tag {
        return Err(Error::Invalid);
    }
    Ok((positive(bytes, 1)?, positive(bytes, 9)?))
}

// Both Order and Report carry the save at offset 17.
fn write_save(b: &mut [u8], s: Save) -> Result<(), Error> {
    put(b, 17, s.owner)?;
    put(b, 25, s.grant)?;
    put(b, 33, s.file)?;
    put(b, 41, s.base)?;
    put(b, 49, s.edits)?;
    put(b, 57, s.bytes as u64)
}

fn read_save(b: &[u8]) -> Result<Save, Error> {
    let bytes = get(b, 57)?;
    if bytes > MAX_BYTES as u64 {
        return Err(Error::Invalid);
    }
    Ok(Save {
        owner: positive(b, 17)?,
        grant: positive(b, 25)?,
        file: positive(b, 33)?,
        base: positive(b, 41)?,
        edits: get(b, 49)?,
        bytes: bytes as usize,
    })
}

fn write_result(bytes: &mut [u8], at: usize, e: Evidence) -> Result<(), Error> {
    let (tag, revision) = match e {
        Evidence::Confirmed(n) => (1, n),
        Evidence::Refused(Reason::NeverBegan) => (2, 0),
        Evidence::Refused(Reason::Changed) => (3, 0),
        Evidence::Refused(Reason::NoSpace) => (4, 0),
        Evidence::Refused(Reason::NotTaken) => (5, 0),
        Evidence::Pending => (6, 0),
        Evidence::Doubt => (7, 0),
        Evidence::Settled => (8, 0),
    };
    let Some(tail) = bytes.get_mut(at..) else { return Err(Error::Invalid) };
    let Some(t) = tail.first_mut() else { return Err(Error::Invalid) };
    *t = tag;
    put(tail, 1, revision)
}

fn read_result(bytes: &[u8], at: usize, report: bool) -> Result<Evidence, Error> {
    let Some(tail) = bytes.get(at..) else { return Err(Error::Invalid) };
    let Some(tag) = tail.first() else { return Err(Error::Invalid) };
    let rev = get(tail, 1)?;
    match (*tag, rev) {
        (1, n) if n != 0 => Ok(Evidence::Confirmed(n)),
        (2, 0) => Ok(Evidence::Refused(Reason::NeverBegan)),
        (3, 0) => Ok(Evidence::Refused(Reason::Changed)),
        (4, 0) => Ok(Evidence::Refused(Reason::NoSpace)),
        (5, 0) if report => Ok(Evidence::Refused(Reason::NotTaken)),
        (6, 0) if report => Ok(Evidence::Pending),
        (7, 0) if report => Ok(Evidence::Doubt),
        (8, 0) if report => Ok(Evidence::Settled),
        _ => Err(Error::Invalid),
    }
}

impl Draft {
    pub const SIZE: usize = 17;
    pub fn encode(self, b: &mut [u8]) -> Result<(), Error> {
        header(b, Self::SIZE, DRAFT, self.stream, self.number)
    }
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let (stream, number) = fields(b, Self::SIZE, DRAFT)?;
        Ok(Self { stream, number })
    }
}

impl Ticket {
    pub const SIZE: usize = 17;
    pub fn encode(self, b: &mut [u8]) -> Result<(), Error> {
        header(b, Self::SIZE, TICKET, self.stream, self.serial)
    }
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let (stream, serial) = fields(b, Self::SIZE, TICKET)?;
        Ok(Self { stream, serial })
    }
}

impl Order {
    pub const SIZE: usize = 73;
    pub fn encode(self, b: &mut [u8]) -> Result<(), Error> {
        header(b, Self::SIZE, ORDER, self.ticket.stream, self.ticket.serial)?;
        write_save(b, self.save)?;
        put(b, 65, self.draft.number)
    }
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let (stream, serial) = fields(b, Self::SIZE, ORDER)?;
        let draft = Draft { stream, number: positive(b, 65)? };
        Ok(Self { ticket: Ticket { stream, serial }, draft, save: read_save(b)? })
    }
}

impl Answer {
    pub const SIZE: usize = 26;
    pub fn encode(self, b: &mut [u8]) -> Result<(), Error> {
        header(b, Self::SIZE, ANSWER, self.ticket.stream, self.ticket.serial)?;
        write_result(b, 17, self.evidence)
    }
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let (stream, serial) = fields(b, Self::SIZE, ANSWER)?;
        Ok(Self { ticket: Ticket { stream, serial }, evidence: read_result(b, 17, false)? })
    }
}

impl Recovery {
    pub const SIZE: usize = 17;
    pub fn encode(self, b: &mut [u8]) -> Result<(), Error> {
        header(b, Self::SIZE, RECOVERY, self.old, self.new)
    }
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let (old, new) = fields(b, Self::SIZE, RECOVERY)?;
        if new <= old {
            return Err(Error::Invalid);
        }
        Ok(Self { old, new })
    }
}

impl Report {
    pub const SIZE: usize = 74;
    pub fn encode(self, b: &mut [u8]) -> Result<(), Error> {
        header(b, Self::SIZE, REPORT, self.draft.stream, self.draft.number)?;
        write_save(b, self.save)?;
        write_result(b, 65, self.evidence)
    }
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let (stream, number) = fields(b, Self::SIZE, REPORT)?;
        Ok(Self { draft: Draft { stream, number }, save: read_save(b)?, evidence: read_result(b, 65, true)? })
    }
}
