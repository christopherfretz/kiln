// A concrete name resolved while synthesizing an implicit member guide
// has no guide specialization yet. Its miss names the written template.
//@ std: c++20
//@ written-refs: implicit-guide-pre-key.refs
namespace n { struct S { using X = int; }; }
template<class T> struct Outer {
    template<class U> struct Inner {
        Inner(U, typename T::X) {}
    };
};
Outer<n::S>::Inner i(42, 7);
