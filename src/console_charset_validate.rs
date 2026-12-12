//! Structural validation before embedded token tables become executable.
use super::super::facts::FactResult;
use super::Table;

fn leaf(entry: u32, table: &Table) -> FactResult<()> {
    let index = (entry & 0x0fff_ffff) as usize;
    let valid = match entry >> 28 {
        0 => entry <= 0x0010_ffff,
        2 => index < table.pool.len(),
        8 => (1..=4).contains(&index),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err("invalid embedded charset leaf".into())
    }
}

fn height(
    node: usize,
    depth: u8,
    table: &Table,
    active: &mut [bool],
    heights: &mut [u8],
) -> FactResult<u8> {
    if depth > 4 {
        return Err("embedded charset token exceeds four bytes".into());
    }
    if active[node] {
        return Err("cyclic embedded charset token table".into());
    }
    if heights[node] != 0 {
        return Ok(heights[node]);
    }
    active[node] = true;
    let mut maximum = 1;
    for &entry in &table.nodes[node * 256..(node + 1) * 256] {
        if entry >> 28 == 4 {
            maximum = maximum.max(
                1 + height(
                    (entry & 0x0fff_ffff) as usize,
                    depth + 1,
                    table,
                    active,
                    heights,
                )?,
            );
        }
    }
    active[node] = false;
    if maximum > 4 {
        return Err("embedded charset token exceeds four bytes".into());
    }
    heights[node] = maximum;
    Ok(maximum)
}

fn gb_ranges(table: &Table, gb_nodes: &[bool]) -> FactResult<()> {
    let any = gb_nodes.iter().any(|&value| value);
    if !any {
        return if table.ranges.is_empty() {
            Ok(())
        } else {
            Err("unused embedded GB18030 ranges".into())
        };
    }
    if table.roots.len() != 1 {
        return Err("GB18030 table requires one root".into());
    }
    let root = table.roots[0];
    let mut reached = vec![false; gb_nodes.len()];
    for (node, entries) in table.nodes.chunks_exact(256).enumerate() {
        for (byte, &entry) in entries.iter().enumerate() {
            if entry >> 28 == 4 && gb_nodes[(entry & 0x0fff_ffff) as usize] {
                if node != root || !(0x81..=0xfe).contains(&byte) {
                    return Err("invalid GB18030 lead path".into());
                }
                reached[(entry & 0x0fff_ffff) as usize] = true;
            }
            if entry >> 28 == 1 && (node == root || !(0x30..=0x39).contains(&byte)) {
                return Err("invalid GB18030 continuation marker".into());
            }
        }
    }
    if gb_nodes
        .iter()
        .zip(reached)
        .any(|(&is_gb, seen)| is_gb && !seen)
    {
        return Err("unreachable GB18030 continuation marker".into());
    }
    let limit = 126 * 10 * 126 * 10;
    let mut next = 0;
    for &[start, end, base] in &table.ranges {
        if start != next || end < start || end >= limit {
            return Err("invalid embedded GB18030 range bounds".into());
        }
        if base != u32::MAX
            && base
                .checked_add(end - start)
                .is_none_or(|last| last > 0x0010_ffff)
        {
            return Err("invalid embedded GB18030 range scalar".into());
        }
        next = end + 1;
    }
    if next != limit {
        return Err("incomplete embedded GB18030 ranges".into());
    }
    Ok(())
}

pub(super) fn table(name: &str, table: &Table) -> FactResult<()> {
    let count = table.nodes.len() / 256;
    if count == 0 || table.roots.is_empty() || table.roots.iter().any(|&root| root >= count) {
        return Err("invalid embedded charset roots".into());
    }
    let mut gb_nodes = vec![false; count];
    for (index, &entry) in table.nodes.iter().enumerate() {
        let value = (entry & 0x0fff_ffff) as usize;
        match entry >> 28 {
            0 | 2 | 8 => leaf(entry, table)?,
            1 if entry == 0x1000_0000 && name == "GB18030" => gb_nodes[index / 256] = true,
            3 if value < table.roots.len() => {}
            4 if value < count => {}
            6 if value < table.effects.len() => {}
            _ => return Err("invalid embedded charset token reference".into()),
        }
    }
    for &(state, entry) in &table.effects {
        if state >= table.roots.len() {
            return Err("invalid embedded charset effect state".into());
        }
        leaf(entry, table)?;
    }
    let mut active = vec![false; count];
    let mut heights = vec![0; count];
    for node in 0..count {
        height(node, 1, table, &mut active, &mut heights)?;
    }
    gb_ranges(table, &gb_nodes)
}
