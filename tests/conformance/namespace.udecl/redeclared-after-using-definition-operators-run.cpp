// [temp.res.general]/1: as redeclared-after-using-definition-run.cpp, for the
// calls no name is written for: of an object (`d(0)`), a subscript with two
// arguments, and of `begin` and `end` by a range-based for statement.
// clang 22 and 19 agree; GCC 13, 14 and 16.1 look `operator()`, `begin` and
// `end` up again and use the default argument (WP-5941).
//@ expect: run
//@ skip(gcc): GCC uses the default argument added after the template
struct B {
  int operator()(int, int);
  int operator()(long);
  int operator[](int, int, int);
  int operator[](int, long);
  int *begin(int);
  template <class... A> int *begin(A...);
  int *end(int);
  template <class... A> int *end(A...);
};
struct D : B {
  using B::begin;
  using B::end;
  using B::operator();
  using B::operator[];
};
int two[2] = {1, 1};
int five[5] = {1, 1, 1, 1, 1};

template <class T> int object(T) {
  D d;
  return d(0);
}
template <class T> int pointer(T) {
  D d, *p = &d;
  return (*p)(0);
}
template <class T> int subscript(T) {
  D d;
  return d[0, 0];
}
template <class T> int range(T) {
  D d;
  int n = 0;
  for (int i : d)
    n += i;
  return n;
}

int B::operator()(int, int b = 5) { return b; }
int B::operator()(long) { return 2; }
int B::operator[](int, int, int b = 5) { return b; }
int B::operator[](int, long) { return 2; }
int *B::begin(int = 0) { return five; }
template <class... A> int *B::begin(A...) { return two; }
int *B::end(int = 0) { return five + 5; }
template <class... A> int *B::end(A...) { return two + 2; }

int main() {
  if (object(0) != 2)
    return 1;
  if (pointer(0) != 2)
    return 2;
  if (subscript(0) != 2)
    return 3;
  return range(0) == 2 ? 0 : 4;
}
