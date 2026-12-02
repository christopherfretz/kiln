// [temp.expl.spec]/3 (CWG727): an explicit specialization of a member
// class template declared in the class template that declares the member
// template. Instantiating R<int> must instantiate the specialization as
// one, not redeclare T as a non-template.
//@ expect: run
//@ std: c++26
//@ exit: 0
template <class Y> struct R {
  template <class X> struct T { static constexpr int t = 0; };
  template <> struct T<int> { static constexpr int t = 19; };
};

template <class Y> struct WithForwardDeclaration {
  template <class X> struct T {};
  template <> struct T<Y>;
  template <> struct T<Y> { static constexpr int selected = sizeof(Y); };
};
static_assert(WithForwardDeclaration<char>::T<char>::selected == sizeof(char));
static_assert(WithForwardDeclaration<long>::T<long>::selected == sizeof(long));

int main() { return R<int>::T<int>::t != 19 || R<int>::T<long>::t != 0; }
