#[derive(Clone, Debug, PartialEq)]
pub enum Record {
    Requested { id: u64 },
    Acknowledged { id: u64 },
    OutcomeUnknown { id: u64 },
}

pub trait DurableLog {
    fn append_and_sync(&mut self, record: Record) -> Result<(), String>;
    fn records(&self) -> Vec<Record>;
}

pub trait Remote {
    fn execute(&mut self, id: u64) -> Result<(), String>;
}

pub fn dispatch(
    log: &mut impl DurableLog,
    remote: &mut impl Remote,
    id: u64,
) -> Result<(), String> {
    log.append_and_sync(Record::Requested { id })?;
    remote.execute(id)?;
    log.append_and_sync(Record::Acknowledged { id })?;
    Ok(())
}

pub fn reopen(log: &mut impl DurableLog) -> Result<Vec<u64>, String> {
    let records = log.records();
    let mut uncertain = Vec::new();
    for record in &records {
        if let Record::Requested { id } = record {
            let terminal = records.iter().any(|later| {
                matches!(later, Record::Acknowledged { id: other } | Record::OutcomeUnknown { id: other } if id == other)
            });
            if !terminal {
                log.append_and_sync(Record::OutcomeUnknown { id: *id })?;
                uncertain.push(*id);
            }
        }
    }
    Ok(uncertain)
}
