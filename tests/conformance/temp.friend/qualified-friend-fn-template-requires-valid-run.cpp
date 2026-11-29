// [temp.over.link]/6, [temp.friend]/1: valid controls for
// qualified-friend-fn-template-requires-mismatch-{nontemplate,dependent}.cpp.
// Unconstrained qualified friend function templates match unconstrained
// members and grant access; constrained qualified friend function templates
// match constrained members with equivalent requires-clauses and grant access
// (non-template qualifier, dependent qualifier, and explicit specialization).
//@ expect: run
//@ strict-diags
//@ stdout: 1 2 3 4 5 6
#include <cstdio>

template <class T> concept C = sizeof(T) == 4;

class SNT;
struct ANT {
  template <class U> static int g(U, const SNT &);
  template <class U> requires C<U> static int gc(U, const SNT &);
};
class SNT {
  template <class U> friend int ANT::g(U, const SNT &);
  template <class U> requires C<U> friend int ANT::gc(U, const SNT &);
  int x = 1;
  int y = 2;
};
template <class U> int ANT::g(U, const SNT &s) { return s.x; }
template <class U> requires C<U> int ANT::gc(U, const SNT &s) { return s.y; }

template <class V> class SDep;
template <class T> struct ADep {
  template <class U> static int g(U, const SDep<T> &);
  template <class U> requires C<U> static int gc(U, const SDep<T> &);
};
template <class V> class SDep {
  template <class U> friend int ADep<V>::g(U, const SDep<V> &);
  template <class U> requires C<U> friend int ADep<V>::gc(U, const SDep<V> &);
  int x = 3;
  int y = 4;
};
template <class T> template <class U> int ADep<T>::g(U, const SDep<T> &s) { return s.x; }
template <class T> template <class U> requires C<U> int ADep<T>::gc(U, const SDep<T> &s) {
  return s.y;
}

class SExpl;
template <class T> struct AExpl {
  template <class U> static int g(U, const SExpl &);
};
template <> struct AExpl<int> {
  template <class U> static int g(U, const SExpl &);
  template <class U> requires C<U> static int gc(U, const SExpl &);
};
class SExpl {
  template <class U> friend int AExpl<int>::g(U, const SExpl &);
  template <class U> requires C<U> friend int AExpl<int>::gc(U, const SExpl &);
  int x = 5;
  int y = 6;
};
template <class U> int AExpl<int>::g(U, const SExpl &s) { return s.x; }
template <class U> requires C<U> int AExpl<int>::gc(U, const SExpl &s) { return s.y; }

int main() {
  SNT s1;
  SDep<int> s2;
  SExpl s3;
  std::printf("%d %d %d %d %d %d\n", ANT::g('a', s1), ANT::gc(1, s1), ADep<int>::g('a', s2),
              ADep<int>::gc(1, s2), AExpl<int>::g('a', s3), AExpl<int>::gc(1, s3));
}
