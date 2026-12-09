// [basic.stc.dynamic.allocation]/3: -Werror=new-returns-null promotes the
// default-on warning to an error.
//@ verify
//@ args: -Werror=new-returns-null

using size_t = decltype(sizeof(0));
struct Tag {};
void* operator new(size_t, Tag) {
  return nullptr; // expected-error {{'operator new' should not return a null pointer unless it is declared 'throw()' or 'noexcept'}}
}
