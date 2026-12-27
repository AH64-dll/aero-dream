//! Loops that fill several lists at once. All of it is safe: each thread owns its part of every list.
use crate::Pool;

/// Something that can be cut in two at a place, so that every part goes to one thread. Slices, and tuples and arrays
/// of such things, which are all cut at the same place.
pub trait Cut: Sized + Send {
    fn cut(self, at: usize) -> (Self, Self);
}

impl<T: Send> Cut for &mut [T] {
    fn cut(self, at: usize) -> (Self, Self) {
        self.split_at_mut(at)
    }
}

/// A list with this many elements for each step of the loop, such as four bytes for each pixel.
pub struct Times<'a, T>(pub usize, pub &'a mut [T]);

impl<T: Send> Cut for Times<'_, T> {
    fn cut(self, at: usize) -> (Self, Self) {
        let (a, b) = self.1.split_at_mut(at * self.0);
        (Times(self.0, a), Times(self.0, b))
    }
}

impl<C: Cut, const N: usize> Cut for [C; N] {
    fn cut(self, at: usize) -> (Self, Self) {
        let mut rest = Vec::with_capacity(N);
        let first = self.map(|c| {
            let (a, b) = c.cut(at);
            rest.push(b);
            a
        });
        let mut rest = rest.into_iter();
        (first, std::array::from_fn(|_| rest.next().expect("one for each")))
    }
}

macro_rules! tuples {
    ($($name:ident $part:tt)*) => {
        impl<$($name: Cut),*> Cut for ($($name,)*) {
            fn cut(self, at: usize) -> (Self, Self) {
                let all = ($(self.$part.cut(at),)*);
                (($(all.$part.0,)*), ($(all.$part.1,)*))
            }
        }
    };
}

tuples!(A 0 B 1);
tuples!(A 0 B 1 C 2);
tuples!(A 0 B 1 C 2 D 3);
tuples!(A 0 B 1 C 2 D 3 E 4);

impl Pool {
    /// Like `slices`, for several lists that belong together: `pool.parts(n, 64, (&mut a[..], &mut b[..]), |start, (a, b)| ..)`.
    /// Panics if one of them has fewer than `count` elements.
    pub fn parts<C: Cut>(&self, count: usize, grain: usize, all: C, work: impl Fn(usize, C) + Sync) {
        let grain = grain.max(1);
        if count == 0 {
            return;
        }
        let mut rest = all.cut(count).0;
        if count <= grain || self.threads() == 1 {
            return work(0, rest);
        }
        let mut pieces = Vec::with_capacity(count.div_ceil(grain));
        let mut start = 0;
        while count - start > grain {
            let (one, more) = rest.cut(grain);
            pieces.push((start, Some(one)));
            rest = more;
            start += grain;
        }
        pieces.push((start, Some(rest)));
        self.slices(&mut pieces, 1, |_, some| {
            for (start, one) in some {
                if let Some(one) = one.take() {
                    work(*start, one);
                }
            }
        });
    }

    /// Parts of different lengths: part `i` of `count` goes from `begin(i)` to `begin(i + 1)`, and `begin(0)` is 0.
    /// A thread takes `grain` of them at a time. Panics if the beginnings go down or past the end.
    pub fn spans<T: Send>(&self, count: usize, grain: usize, all: &mut [T], begin: impl Fn(usize) -> usize + Sync, work: impl Fn(usize, &mut [T]) + Sync) {
        let grain = grain.max(1);
        let each = |first: usize, last: usize, mut rest: &mut [T]| {
            for i in first..last {
                let (one, more) = rest.split_at_mut(begin(i + 1) - begin(i));
                work(i, one);
                rest = more;
            }
        };
        if count <= grain || self.threads() == 1 {
            return each(0, count, all);
        }
        let mut pieces = Vec::with_capacity(count.div_ceil(grain));
        let mut rest = all;
        for first in (0..count).step_by(grain) {
            let last = (first + grain).min(count);
            let (one, more) = rest.split_at_mut(begin(last) - begin(first));
            pieces.push((first, last, one));
            rest = more;
        }
        self.slices(&mut pieces, 1, |_, some| {
            for (first, last, one) in some {
                each(*first, *last, one);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_lists_at_once() {
        for threads in [1, 5] {
            let pool = Pool::new(threads);
            for count in [0usize, 1, 7, 100, 1001] {
                let (mut a, mut b, mut c) = (vec![0usize; count + 3], vec![0usize; count * 2], [vec![0usize; count], vec![0usize; count]]);
                let [c0, c1] = &mut c;
                pool.parts(count, 8, (&mut a[..], Times(2, &mut b), [&mut c0[..], &mut c1[..]]), |start, (a, b, [c0, c1])| {
                    assert!(a.len() == c0.len() && b.1.len() == a.len() * 2);
                    for i in 0..a.len() {
                        a[i] += start + i + 1;
                        b.1[i * 2 + 1] += start + i + 1;
                        c0[i] += 1;
                        c1[i] += c0[i] + 1;
                    }
                });
                assert!(a.iter().enumerate().all(|(i, x)| *x == if i < count { i + 1 } else { 0 }));
                assert!(b.iter().enumerate().all(|(i, x)| *x == if i % 2 == 1 { i / 2 + 1 } else { 0 }));
                assert!(c[0].iter().all(|x| *x == 1) && c[1].iter().all(|x| *x == 2));
            }
        }
    }

    #[test]
    fn uneven_parts() {
        let begin: Vec<usize> = (0..=200).map(|i: usize| i * i / 7).collect();
        for threads in [1, 5] {
            let mut all = vec![usize::MAX; begin[200] + 5];
            Pool::new(threads).spans(200, 9, &mut all, |i| begin[i], |i, one| {
                assert_eq!(one.len(), begin[i + 1] - begin[i]);
                one.fill(i);
            });
            assert!((0..200).all(|i| all[begin[i]..begin[i + 1]].iter().all(|x| *x == i)));
            assert!(all[begin[200]..].iter().all(|x| *x == usize::MAX));
        }
    }
}
