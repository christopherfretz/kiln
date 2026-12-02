// [temp.explicit]/14, GNU `weak`: a `weak` inline function under an
// explicit instantiation declaration, or a GNU inline one, is defined
// `weak` where used, at every optimization level (clang
// `getLLVMLinkageForDeclarator` tests `weak` before
// `GVA_AvailableExternally`), with no comdat of its own (clang
// `shouldBeInCOMDAT`); a `weak` destructor keeps its `D5` comdat with the
// complete-object variant as an alias. A `used` one is defined even when
// unused. The emission query answers OnUse and Always(Retained), not
// Elsewhere (spec/abi.md "Emission query"). The -O1 case of
// weak_extern_template.cpp, where an inline function under an explicit
// instantiation declaration that is not `weak` is `available_externally`.
//@ args: -O1 -Xclang -disable-llvm-passes
template <class T> struct X {
  __attribute__((weak)) int f() { return 1; }
  int h() { return 3; }
  __attribute__((weak)) ~X() {}
};
extern template struct X<int>;
int usex(X<int> &x) { return x.f() + x.h(); }
void usexd() { X<int> x; }
template <class T> __attribute__((weak)) inline T wt(T t) { return t; }
extern template int wt<int>(int);
int usewt() { return wt(1); }
template <class T> struct Y { [[gnu::used, gnu::weak]] int f() { return 1; } };
extern template struct Y<int>;
Y<int> yi;
extern inline __attribute__((gnu_inline, weak)) int gi(int x) { return x; }
int usegi() { return gi(2); }
