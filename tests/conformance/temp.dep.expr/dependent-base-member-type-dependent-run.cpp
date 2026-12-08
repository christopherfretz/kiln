// WP-4785: Clang 19 and 22 treat a member of the current instantiation
// inherited from a non-dependent base as type-dependent when the class has a
// dependent base (either through a qualified name traversing the class with
// the dependent base, or through `this`/implicit-`this`/object member access
// to an inherited non-static data member or member function). Enclosing
// unqualified calls and operators therefore defer lookup to instantiation and
// run ADL there. Direct members, direct non-dependent `using`-declarations,
// unqualified static/type lookups, qualifiers naming only the non-dependent
// base, and classes without a dependent base remain bound at definition time.
//@ expect: run
//@ std: c++20

namespace assoc {
struct Arg {
  constexpr operator int() const { return 4; }
};
struct OpArg {
  constexpr operator int() const { return 3; }
};
} // namespace assoc

constexpr bool check(int) { return false; }
constexpr bool check_op(int) { return false; }
constexpr bool checkmp(bool) { return false; }

struct Base {
  static constexpr assoc::Arg arg{};
  static constexpr assoc::OpArg oparg{};
  assoc::Arg field{};
  enum { ev = 0 };
  struct Nested {
    constexpr operator int() const { return 4; }
  };
  struct Sub {
    static constexpr assoc::Arg sub_arg{};
    struct Sub2 {
      static constexpr assoc::Arg deep{};
    };
  };
  static constexpr assoc::Arg smf() { return {}; }
  static constexpr assoc::Arg ov(int) { return {}; }
  static constexpr assoc::Arg ov(double) { return {}; }
  template <class> static constexpr assoc::Arg vt{};
  template <class> static constexpr assoc::Arg tsmf() { return {}; }
  constexpr assoc::Arg mf() const { return {}; }
};

struct Mid : Base {};
template <class T> struct WrapBase : Base, T {};

// --- Deferred to instantiation (ADL finds assoc::check / assoc::operator+): ---

// Exact repro + qualified forms through current instantiation with dependent base.
template <class T> struct Small : Base, T {
  static_assert(check(Small::arg));
  static_assert(check(Small<T>::arg));
  static_assert(check(Small::smf()));
  static_assert(check(Small::ov(1)));
  static_assert(check(Small::template vt<int>));
  static_assert(check(Small::template tsmf<int>()));
  static_assert(check(Small::Sub::sub_arg));
  static_assert(check(Small::Sub::Sub2::deep));
  static_assert(check(typename Small::Nested{}));
  static_assert(check(*(&Small::arg)));
  static_assert(check(true ? Small::arg : Base::arg));
  static_assert(check_op(Small::oparg + 1));
  static_assert(check_op(Small::oparg == 1));
  static_assert(check_op(~Small::oparg));

  constexpr bool member_forms() const {
    return check(this->arg)
        && check((*this).arg)
        && check(this->field)
        && check((*this).field)
        && check(field)
        && check(this->Small::field)
        && check(this->Base::field)
        && check(Small::field)
        && check(Base::field)
        && check(decltype(Small::field){})
        && check(this->mf())
        && check(mf())
        && check(Small::mf())
        && check(this->Small::mf())
        && check(Base::mf())
        && check(this->smf())
        && checkmp(&Small::field)
        && checkmp(&Small<T>::field)
        && checkmp(&Small::mf)
        && checkmp(&Small<T>::mf)
        && [] { return check(Small::arg); }();
  }

  constexpr bool p() const { return checkmp(&Small::field); }
  constexpr bool q() const { return checkmp(&Small::mf); }

  static constexpr bool take_obj(const Small &x) { return check(x.field); }
  static constexpr bool out_of_line();
};

template <class T> constexpr bool Small<T>::out_of_line() {
  return check(Small::arg);
}

// Indirect non-dependent base + dependent base.
template <class T> struct IndirectBase : Mid, T {
  static_assert(check(IndirectBase::arg));
};

// Transitive dependent base.
template <class T> struct TransitiveDep : WrapBase<T> {
  static_assert(check(TransitiveDep::arg));
};

// Virtual dependent base.
template <class T> struct VirtualDep : Base, virtual T {
  static_assert(check(VirtualDep::arg));
};

// Partial specialization with dependent base.
template <class T> struct Partial {};
template <class T> struct Partial<T *> : Base, T {
  static_assert(check(Partial::arg));
  static_assert(check(Partial<T *>::arg));
};

// Nested class with dependent base.
template <class T> struct OuterWithNested {
  struct Inner : Base, T {
    static_assert(check(Inner::arg));
  };
};

// Nested class referencing enclosing class's inherited member.
template <class T> struct EnclosingDep : Base, T {
  struct Inner {
    static_assert(check(EnclosingDep::arg));
  };
};

// --- Controls bound at definition time (no ADL; pick ::check(int) == false): ---

template <class T> struct DirectMember : Base, T {
  static constexpr assoc::Arg arg{};
  static constexpr assoc::Arg smf() { return {}; }
  assoc::Arg direct_field{};
  static_assert(!check(DirectMember::arg));
  static_assert(!check(DirectMember::smf()));
  constexpr bool direct_fields() const {
    return !check(this->direct_field) && !check(direct_field);
  }
};

template <class T> struct DirectUsing : Base, T {
  using Base::arg;
  using Base::smf;
  static_assert(!check(DirectUsing::arg));
  static_assert(!check(DirectUsing::smf()));
};

template <class T> struct UnqualAndBaseQual : Base, T {
  static_assert(!check(arg));
  static_assert(!check(smf()));
  static_assert(!check(Base::arg));
  static_assert(!check(Base::smf()));
  static_assert(!check_op(Base::oparg + 1));
  static_assert(!check_op(oparg + 1));
  static_assert(!::check(UnqualAndBaseQual::arg));
  static_assert(!checkmp(&Base::field));
  static_assert(!checkmp(&Base::mf));
};

template <class T> struct OuterInnerNoDep : T {
  struct Inner : Base {
    static_assert(!check(Inner::arg));
  };
};

template <class T> struct NoDepBase : Base {
  static_assert(!check(NoDepBase::arg));
  static_assert(!check(NoDepBase<T>::arg));
  static_assert(!check(NoDepBase::smf()));
  static_assert(!check(NoDepBase::ov(1)));
  static_assert(!check(NoDepBase::template vt<int>));
  static_assert(!check(NoDepBase::template tsmf<int>()));
  static_assert(!check(NoDepBase::Sub::sub_arg));
  static_assert(!check(NoDepBase::Sub::Sub2::deep));
  static_assert(!check(*(&NoDepBase::arg)));
  static_assert(!check_op(NoDepBase::oparg + 1));
  static_assert(!check_op(NoDepBase::oparg == 1));
  static_assert(!check_op(~NoDepBase::oparg));
  static_assert(!check(arg));
  static_assert(!check(smf()));
};

// Late-declared associated-namespace overloads found only by instantiation-time ADL.
namespace assoc {
constexpr bool check(Arg) { return true; }
struct OpTag {
  constexpr operator int() const { return 0; }
};
constexpr OpTag operator+(OpArg, int) { return {}; }
constexpr OpTag operator==(OpArg, int) { return {}; }
constexpr OpTag operator~(OpArg) { return {}; }
constexpr bool check_op(OpTag) { return true; }
} // namespace assoc

constexpr bool check(Base::Nested) { return true; }
constexpr bool checkmp(assoc::Arg Base::*) { return true; }
constexpr bool checkmp(assoc::Arg (Base::*)() const) { return true; }

struct Empty {};

int main() {
  Small<Empty> s{};
  if (!s.member_forms() || !s.p() || !s.q() || !Small<Empty>::take_obj(s)
      || !Small<Empty>::out_of_line())
    return 1;

  IndirectBase<Empty> ib{};
  TransitiveDep<Empty> td{};
  VirtualDep<Empty> vd{};
  Partial<Empty *> p{};
  OuterWithNested<Empty>::Inner own{};
  EnclosingDep<Empty>::Inner ed{};
  (void)ib;
  (void)td;
  (void)vd;
  (void)p;
  (void)own;
  (void)ed;

  DirectMember<Empty> dm{};
  if (!dm.direct_fields())
    return 2;

  DirectUsing<Empty> du{};
  UnqualAndBaseQual<Empty> ub{};
  OuterInnerNoDep<Empty>::Inner oi{};
  NoDepBase<Empty> nd{};
  (void)du;
  (void)ub;
  (void)oi;
  (void)nd;
  return 0;
}
