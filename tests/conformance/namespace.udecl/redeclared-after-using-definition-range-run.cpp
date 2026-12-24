// [temp.nondep]/1, [stmt.ranged]/1: a range-based for statement in a
// template whose range does not depend on the template's parameters is
// formed again by the instantiation, with the member functions `begin` and
// `end` the definition selected: here overloads that are better only with
// the default argument added after the template. The iterator is a class,
// whose `begin()` initializes `__begin` through a copy before C++17. The
// ranges beside it select nothing: an array, and functions that are no
// members. clang 22 and 19 agree; GCC 13, 14 and 16.1 look `begin` and
// `end` up again (WP-5941).
//@ expect: run
//@ std: c++14
//@ skip(gcc): GCC uses the default argument added after the template
struct It {
  int *p;
  It(int *q) : p(q) {}
  It(const It &o) : p(o.p) {}
  ~It() {}
  int &operator*() const { return *p; }
  It &operator++() {
    ++p;
    return *this;
  }
  bool operator!=(const It &o) const { return p != o.p; }
};
struct B {
  It begin(int);
  template <class... A> It begin(A...);
  It end(int);
  template <class... A> It end(A...);
};
struct D : B {
  using B::begin;
  using B::end;
};
struct SB {
  static int *begin(int);
  template <class... A> static int *begin(A...);
  static int *end(int);
  template <class... A> static int *end(A...);
};
struct S : SB {
  using SB::begin;
  using SB::end;
};
int two[2] = {1, 1};
int five[5] = {1, 1, 1, 1, 1};
namespace n {
struct R {};
int *begin(R) { return five; }
int *end(R) { return five + 3; }
} // namespace n

template <class T> int member(T) {
  D d;
  int s = 0;
  for (int i : d)
    s += i;
  return s;
}
template <class T> int static_member(T) {
  S d;
  int s = 0;
  for (int i : d)
    s += i;
  return s;
}
template <class T> int array(T) {
  int s = 0;
  for (int i : five)
    s += i;
  return s;
}
template <class T> int no_member(T) {
  int s = 0;
  for (int i : n::R{})
    s += i;
  return s;
}
template <class T> int list(T) {
  int a[] = {1, 2, 3}, s = 0;
  for (int &i : a)
    s += i;
  return s;
}

It B::begin(int = 0) { return five; }
template <class... A> It B::begin(A...) { return two; }
It B::end(int = 0) { return five + 5; }
template <class... A> It B::end(A...) { return two + 2; }
int *SB::begin(int = 0) { return five; }
template <class... A> int *SB::begin(A...) { return two; }
int *SB::end(int = 0) { return five + 5; }
template <class... A> int *SB::end(A...) { return two + 2; }

int main() {
  if (member(0) != 2)
    return 1;
  if (array(0) != 5)
    return 2;
  if (no_member(0) != 3)
    return 3;
  if (static_member(0) != 2)
    return 5;
  return list(0) == 6 ? 0 : 4;
}
