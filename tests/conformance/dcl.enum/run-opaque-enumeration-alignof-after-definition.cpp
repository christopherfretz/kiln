// [EXT] An `alignof` operand after the definition of an opaque enumeration
// has the alignment the definition gives it with `aligned`; so has the operand
// `T` of a template that is instantiated for the enumeration after the
// definition, whatever a constant expression asked before.
//@ std: c++20
//@ skip(clang): clang 19 keeps the alignment first asked for (clang 22 agrees with kiln)
//@ skip(gcc): ignores the attribute on the definition
//@ expect: run
//@ stdout: unread 8 8 8
//@ stdout: read 8 8 8
//@ stdout: early 1
extern "C" int printf(const char *, ...);
enum Unread : char;
enum Read : char;
constexpr int first = alignof(Read);
template <class T> int of_parameter() { return alignof(T); }
template <class T> constexpr int variable_of_parameter = alignof(T);
template <class T> constexpr int early_variable = alignof(T);
constexpr int early = early_variable<Read>;
int calls() { return of_parameter<Unread>() * 10 + of_parameter<Read>(); }
enum __attribute__((aligned(8))) Unread : char { U };
enum __attribute__((aligned(8))) Read : char { R };
int unread() { return alignof(Unread); }
int read() { return alignof(Read); }
int main() {
  static_assert(first == 1 && alignof(Read) == 8 && alignof(Unread) == 8);
  printf("unread %d %d %d\n", unread(), of_parameter<Unread>(), variable_of_parameter<Unread>);
  printf("read %d %d %d\n", read(), of_parameter<Read>(), variable_of_parameter<Read>);
  printf("early %d\n", early);
  return calls() != 88;
}
