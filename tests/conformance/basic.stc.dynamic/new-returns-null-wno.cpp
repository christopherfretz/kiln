// [basic.stc.dynamic.allocation]/3: -Wno-new-returns-null silences the warning.
//@ verify
//@ args: -Wno-new-returns-null
// expected-no-diagnostics

using size_t = decltype(sizeof(0));
struct Tag {};
void* operator new(size_t, Tag) { return nullptr; }
void* operator new[](size_t, Tag) { return 0; }
template <class T>
void* operator new(size_t, Tag, T) {
  return nullptr;
}
