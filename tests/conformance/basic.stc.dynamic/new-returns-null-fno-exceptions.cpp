// [basic.stc.dynamic.allocation]/3: -fno-exceptions does not suppress
// -Wnew-returns-null; only an explicit non-throwing exception specification does.
//@ verify
//@ args: -fno-exceptions

using size_t = decltype(sizeof(0));
struct T1 {};
struct T2 {};

void* operator new(size_t, T1) {
  return nullptr; // expected-warning {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
void* operator new(size_t, T2) noexcept { return nullptr; }
