// An explicit specialization that does not repeat the `constructor` of the
// template's definition is a constructor function: a member's takes the
// attribute from the member the class specialization declared, a function
// template's from the template (WP-4505). g++ calls neither. A
// specialization declared before the definition with the attribute takes
// nothing, and one's own priority is kept.
//@ expect: run
//@ stdout: own member function main early
extern "C" int printf(const char*, ...);
template <class T> struct M { static void c(); };
template <> void M<char>::c();
template <class T> __attribute__((constructor)) void M<T>::c() {}
template <> void M<int>::c() { printf("member "); }
template <> __attribute__((constructor(200))) void M<long>::c() { printf("own "); }
template <> void M<char>::c() { printf("early\n"); }
template <class T> void t();
template <class T> __attribute__((constructor)) void t() {}
template <> void t<int>() { printf("function "); }
int main() {
  printf("main ");
  M<char>::c();
}
