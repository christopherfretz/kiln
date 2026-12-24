// [temp.over.link]/5, [temp.type]/1: a requires-expression of an alias
// template in a class template specialization names `M`'s argument, not the
// parameter of `M`. Two such types are the same type exactly when the
// arguments of the parameters it names are.
//@ std: c++20
//@ expect: run
//@ requires: clang>=22
struct Y { char c[1]; };
struct Z { char c[2]; };
template <bool B> struct V { static constexpr bool v = B; };
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;

template <class O> struct M {
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
  template <class T> using B = V<requires { requires sizeof(O) == 1; requires sizeof(T) == 2; }>;
  template <class T> using NoO = V<requires { requires sizeof(T) == 2; requires sizeof(T *) == 1; }>;
  template <class P> struct I {
    template <class T>
    using A = V<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; requires sizeof(P) == 2; }>;
  };
};
template <class... Os> struct Pk {
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires (sizeof(Os) + ...) == 3; }>;
};
template <int N, template <class> class TT> struct Mn {
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires sizeof(TT<char>) == N; }>;
};
template <class T> struct One { char c; };
template <class T> struct Two { char c[2]; };

// Two functions: a call finds the one whose type is the argument's.
template <class T> int h(typename M<Y>::template A<T> *) { return 1; }
template <class T> int h(typename M<Z>::template A<T> *) { return 2; }
template <class T> int k(typename M<Y>::template B<T> *) { return 1; }
template <class T> int k(typename M<Z>::template B<T> *) { return 2; }
template <class T> int p(typename M<Y>::template I<Z>::template A<T> *) { return 1; }
template <class T> int p(typename M<Z>::template I<Y>::template A<T> *) { return 2; }
template <class T> int q(typename Pk<Y, Z>::template A<T> *) { return 1; }
template <class T> int q(typename Pk<Y>::template A<T> *) { return 2; }
template <class T> int r(typename Mn<1, One>::template A<T> *) { return 1; }
template <class T> int r(typename Mn<1, Two>::template A<T> *) { return 2; }

// One function: `NoO` does not name `O`, and an equal argument is equal.
template <class T> int one(typename M<Y>::template NoO<T> *);
template <class T> int one(typename M<Z>::template NoO<T> *) { return 1; }
template <class T> int again(typename M<Y>::template A<T> *);
template <class T> int again(typename M<Y>::template A<T> *) { return 1; }

int main() {
  V<true> t;
  V<false> f;
  if (h<Z>(&t) * 10 + h<Z>(&f) != 12) return 1;
  if (k<Z>(&t) * 10 + k<Z>(&f) != 12) return 2;
  if (p<Z>(&t) * 10 + p<Z>(&f) != 12) return 3;
  if (q<Z>(&t) * 10 + q<Z>(&f) != 12) return 4;
  if (r<Z>(&t) * 10 + r<Z>(&f) != 12) return 5;
  if (one<Z>(&f) != 1 || again<Z>(&t) != 1) return 6;
}
