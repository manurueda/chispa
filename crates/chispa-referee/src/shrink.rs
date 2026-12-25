//! From a long list that fails to a short one that still does.

/// Takes away what is not needed, and then changes each thing for the first of its `simpler` forms
/// that will do. `fails` is asked about every candidate, and may give up.
///
/// It begins with the last few, because what goes wrong at the end has usually begun shortly before. Then comes
/// [delta debugging](https://www.debuggingbook.org/html/DeltaDebugger.html), which tries to remove large pieces first.
/// The result fails, and removing any one thing stops it.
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
    keep_the_last(&mut list, &mut fails)?;
    loop {
        remove(&mut list, &mut fails)?;
        if !simplify(&mut list, &simpler, &mut fails)? {
            return Ok(list);
        }
    }
}

/// Leaves only the last ones, if a part of them is enough. All the tries together have about as many things as the
/// list.
fn keep_the_last<T: Clone, E>(list: &mut Vec<T>, fails: &mut dyn FnMut(&[T]) -> Result<bool, E>) -> Result<(), E> {
    let mut count = 1;
    while count < list.len() {
        let last = list[list.len() - count..].to_vec();
        if fails(&last)? {
            *list = last;
            break;
        }
        count *= 2;
    }
    Ok(())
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
    fn what_began_at_the_end_is_found_at_once() {
        let list: Vec<u32> = (1..=64).collect();
        // Whether it is enough, and whether nothing at all is.
        assert_eq!(shrunk(&list, |it| it.contains(&64)), (vec![64], 2));
        let (short, asked) = shrunk(&list, |it| it.contains(&62) && it.contains(&64));
        assert_eq!(short, [62, 64]);
        assert!(asked < 12, "it asked {asked} times");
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
