//! From a long list that fails to a short one that still does.

/// Takes away what is not needed, and then changes each thing for the first of its `simpler` forms
/// that will do. `fails` is asked about every candidate, and may give up.
///
/// The first part is [delta debugging](https://www.debuggingbook.org/html/DeltaDebugger.html): it
/// tries to remove large pieces first. The result fails, and removing any one thing stops it.
pub fn shrink<T: Clone + PartialEq, E>(
    mut list: Vec<T>,
    simpler: impl Fn(&T) -> Vec<T>,
    fails: &mut dyn FnMut(&[T]) -> Result<bool, E>,
) -> Result<Vec<T>, E> {
    // An answer can take minutes, so nothing is asked twice.
    let mut enough: Vec<Vec<T>> = Vec::new();
    let mut fails = |candidate: &[T]| {
        if enough.iter().any(|known| known == candidate) {
            return Ok(false);
        }
        let failed = fails(candidate)?;
        if !failed {
            enough.push(candidate.to_vec());
        }
        Ok(failed)
    };
    loop {
        remove(&mut list, &mut fails)?;
        if !simplify(&mut list, &simpler, &mut fails)? {
            return Ok(list);
        }
    }
}

/// Takes away everything it can, in pieces that get smaller.
fn remove<T: Clone, E>(list: &mut Vec<T>, fails: &mut dyn FnMut(&[T]) -> Result<bool, E>) -> Result<(), E> {
    let mut size = list.len();
    while size > 0 {
        let (before, mut start) = (list.len(), 0);
        while start < list.len() {
            let end = (start + size).min(list.len());
            let candidate = [&list[..start], &list[end..]].concat();
            if fails(&candidate)? {
                *list = candidate;
            } else {
                start = end;
            }
        }
        // One thing that goes can make another one useless.
        if size > 1 || list.len() == before {
            size /= 2;
        }
    }
    Ok(())
}

/// Changes the first thing it can for a simpler one, and says whether there was any.
fn simplify<T: Clone, E>(
    list: &mut [T],
    simpler: &impl Fn(&T) -> Vec<T>,
    fails: &mut dyn FnMut(&[T]) -> Result<bool, E>,
) -> Result<bool, E> {
    for index in 0..list.len() {
        for form in simpler(&list[index]) {
            let mut candidate = list.to_vec();
            candidate[index] = form;
            if fails(&candidate)? {
                list.clone_from_slice(&candidate);
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shrunk(list: &[u32], fails: impl Fn(&[u32]) -> bool) -> (Vec<u32>, usize) {
        let mut asked = 0;
        let mut ask = |candidate: &[u32]| {
            asked += 1;
            Ok::<_, ()>(fails(candidate))
        };
        let short = shrink(list.to_vec(), |it| if *it > 100 { vec![it - 100] } else { vec![] }, &mut ask).unwrap();
        (short, asked)
    }

    #[test]
    fn one_culprit_is_found_quickly() {
        let list: Vec<u32> = (1..=64).collect();
        let (short, asked) = shrunk(&list, |it| it.contains(&37));
        assert_eq!(short, [37]);
        assert!(asked < 30, "it asked {asked} times");
    }

    #[test]
    fn culprits_far_apart_stay_in_order() {
        let list: Vec<u32> = (1..=20).collect();
        let (short, _) = shrunk(&list, |it| {
            let place = |wanted| it.iter().position(|x| *x == wanted);
            matches!((place(3), place(17)), (Some(a), Some(b)) if a < b)
        });
        assert_eq!(short, [3, 17]);
    }

    #[test]
    fn what_is_left_is_made_simpler_if_it_still_fails() {
        assert_eq!(shrunk(&[1, 105, 2], |it| it.iter().any(|x| x % 100 == 5)).0, [5]);
        assert_eq!(shrunk(&[1, 105, 2], |it| it.contains(&105)).0, [105]);
    }

    #[test]
    fn nothing_at_all_may_be_enough() {
        assert_eq!(shrunk(&[1, 2, 3], |_| true).0, [0_u32; 0]);
    }

    #[test]
    fn giving_up_is_passed_on() {
        let mut ask = |_: &[u32]| Err("no compiler");
        assert_eq!(shrink(vec![1, 2], |_| vec![], &mut ask), Err("no compiler"));
    }
}
