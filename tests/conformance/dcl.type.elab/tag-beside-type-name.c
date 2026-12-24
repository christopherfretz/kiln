// C 6.2.3: tags have a name space of their own. A typedef, a function or a
// variable of the same name never competes with `struct S`.
// C++ twins: tag-beside-type-name.cpp, tag-beside-type-name-ok.cpp.
//@ std: c11
struct S { int v; };
typedef int S;
struct S s1;
S i1;
struct T;
typedef struct S T;
struct T *t1;
struct stat { int v; };
int stat(const char *, struct stat *);
struct stat st;
int f(void) {
  typedef int stat;
  struct stat s = {1};
  stat i = 2;
  enum E { A };
  int E = A;
  enum E e = A;
  return s.v + i + E + e;
}
