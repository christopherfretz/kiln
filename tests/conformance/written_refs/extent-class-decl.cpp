// Extent accounting (WP-5026): entity extents for class declarations (member
// typedef with unproven operand, array bound via sizeof, member class,
// unkeyed typedef in a field's class) and variable template declared types
// set the entity summary bit and charge both first and second readers.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-class-decl.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T> struct S { char a[sizeof(T)]; };

// 1. Member typedef holding an unproven operand.
template <class T> struct TypedefHolder {
  using type = IC<bool, noexcept(W<T>())>;
};

// 2. Array bound via sizeof of a dependent class.
template <class T> struct ArrayBoundHolder {
  char buf[sizeof(S<T>)];
  using type = T;
};

// 3. Variable template declared type holding an unproven operand.
template <class T> IC<bool, noexcept(W<T>())> var_decl{};

// 4. Member class holding an unproven member declaration.
template <class T> struct Outer {
  struct Inner {
    using type = IC<bool, noexcept(W<T>())>;
  };
};

// 5. Unkeyed typedef in a field's class propagates to the enclosing class.
template <class T> struct FieldClass {
  using hidden = IC<bool, noexcept(W<T>())>;
  int x;
};
template <class T> struct HasField {
  FieldClass<T> f;
  using type = typename FieldClass<T>::hidden;
};

// First and second readers across key kinds.
template <class T> using AliasTypedef1 = typename TypedefHolder<T>::type;
template <class T> using AliasTypedef2 = typename TypedefHolder<T>::type;
template <class T> using AliasArray1 = typename ArrayBoundHolder<T>::type;
template <class T> using AliasArray2 = typename ArrayBoundHolder<T>::type;
template <class T> using AliasVarDecl1 = decltype(var_decl<T>);
template <class T> using AliasVarDecl2 = decltype(var_decl<T>);
template <class T> using AliasMemberClass1 = typename Outer<T>::Inner::type;
template <class T> using AliasMemberClass2 = typename Outer<T>::Inner::type;
template <class T> using AliasField1 = typename HasField<T>::type;
template <class T> using AliasField2 = typename HasField<T>::type;

template <class T, bool V = TypedefHolder<T>::type::value> struct DefTypedef1 {
  static constexpr bool value = V;
};
template <class T, bool V = TypedefHolder<T>::type::value> struct DefTypedef2 {
  static constexpr bool value = V;
};
template <class T, bool V = decltype(var_decl<T>)::value> struct DefVarDecl1 {
  static constexpr bool value = V;
};
template <class T, bool V = decltype(var_decl<T>)::value> struct DefVarDecl2 {
  static constexpr bool value = V;
};
template <class T, bool V = Outer<T>::Inner::type::value> struct DefMemberClass1 {
  static constexpr bool value = V;
};
template <class T, bool V = Outer<T>::Inner::type::value> struct DefMemberClass2 {
  static constexpr bool value = V;
};

template <class T> struct BaseTypedef1 : TypedefHolder<T>::type {};
template <class T> struct BaseTypedef2 : TypedefHolder<T>::type {};

template <class T> concept SatTypedef1 = TypedefHolder<T>::type::value;
template <class T> concept SatTypedef2 = TypedefHolder<T>::type::value;
template <class T> concept SatField1 = HasField<T>::type::value;
template <class T> concept SatField2 = HasField<T>::type::value;

static_assert(AliasTypedef1<int>::value && !AliasTypedef1<long>::value);
static_assert(AliasTypedef2<int>::value && !AliasTypedef2<long>::value);
static_assert(sizeof(AliasArray1<int>) == sizeof(int) && sizeof(AliasArray1<long>) == sizeof(long));
static_assert(sizeof(AliasArray2<int>) == sizeof(int) && sizeof(AliasArray2<long>) == sizeof(long));
static_assert(AliasVarDecl1<int>::value && !AliasVarDecl1<long>::value);
static_assert(AliasVarDecl2<int>::value && !AliasVarDecl2<long>::value);
static_assert(AliasMemberClass1<int>::value && !AliasMemberClass1<long>::value);
static_assert(AliasMemberClass2<int>::value && !AliasMemberClass2<long>::value);
static_assert(AliasField1<int>::value && !AliasField1<long>::value);
static_assert(AliasField2<int>::value && !AliasField2<long>::value);
static_assert(DefTypedef1<int>::value && !DefTypedef1<long>::value);
static_assert(DefTypedef2<int>::value && !DefTypedef2<long>::value);
static_assert(DefVarDecl1<int>::value && !DefVarDecl1<long>::value);
static_assert(DefVarDecl2<int>::value && !DefVarDecl2<long>::value);
static_assert(DefMemberClass1<int>::value && !DefMemberClass1<long>::value);
static_assert(DefMemberClass2<int>::value && !DefMemberClass2<long>::value);
static_assert(BaseTypedef1<int>::value && !BaseTypedef1<long>::value);
static_assert(BaseTypedef2<int>::value && !BaseTypedef2<long>::value);
static_assert(SatTypedef1<int> && !SatTypedef1<long>);
static_assert(SatTypedef2<int> && !SatTypedef2<long>);
static_assert(SatField1<int> && !SatField1<long>);
static_assert(SatField2<int> && !SatField2<long>);
