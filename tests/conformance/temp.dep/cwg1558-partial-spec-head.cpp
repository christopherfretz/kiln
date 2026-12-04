// CWG 1558 ([temp.alias], [temp.spec.partial.match]): instantiation-dependent
// but non-dependent alias specializations (`void_t<typename T::Nope>` /
// `void_t<typename T::X>`) in class and variable template partial-specialization
// heads (non-pack NTTPs, non-empty pack NTTPs, wrapper-deduced NTTPs, member
// partial specializations, constrained partial specializations, and partial
// ordering). The `Nope` twins SFINAE-reject the partial specialization and fall
// back to the primary template; the `X` twins select the partial specialization.
//@ expect: compile-ok
//@ strict-diags
//@ oracle: gcc
//@ args: -std=c++23

struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
template <class T, class U> using first_t = T;

#define I void_t<typename T::Nope>
#define OK void_t<typename T::X>

// 1. Class template partial specialization with NTTP `I *P` / `OK *P`.
template <class T, void *P = nullptr> struct CP { static constexpr int v = 1; };
template <class T, I *P> struct CP<T *, P> { static constexpr int v = 2; };
static_assert(CP<n::S *>::v == 1);
static_assert(CP<n::S *, nullptr>::v == 1);

template <class T, void *P = nullptr> struct CPOk { static constexpr int v = 1; };
template <class T, OK *P> struct CPOk<T *, P> { static constexpr int v = 2; };
static_assert(CPOk<n::S *>::v == 2);
static_assert(CPOk<n::S *, nullptr>::v == 2);

// 2. Class template partial specialization specializing an `auto` primary NTTP.
template <class T, auto P = (void *)nullptr> struct CPAuto { static constexpr int v = 1; };
template <class T, I *P> struct CPAuto<T, P> { static constexpr int v = 2; };
static_assert(CPAuto<n::S>::v == 1);
static_assert(CPAuto<n::S, (void *)nullptr>::v == 1);

template <class T, auto P = (void *)nullptr> struct CPAutoOk { static constexpr int v = 1; };
template <class T, OK *P> struct CPAutoOk<T, P> { static constexpr int v = 2; };
static_assert(CPAutoOk<n::S>::v == 2);
static_assert(CPAutoOk<n::S, (void *)nullptr>::v == 2);

// 3. Class template partial specialization with an extra specialized argument.
template <class T, int K = 0, void *P = nullptr> struct CP3 { static constexpr int v = 1; };
template <class T, I *P> struct CP3<T, 0, P> { static constexpr int v = 2; };
static_assert(CP3<n::S>::v == 1);
static_assert(CP3<n::S, 0, nullptr>::v == 1);

template <class T, int K = 0, void *P = nullptr> struct CP3Ok { static constexpr int v = 1; };
template <class T, OK *P> struct CP3Ok<T, 0, P> { static constexpr int v = 2; };
static_assert(CP3Ok<n::S>::v == 2);
static_assert(CP3Ok<n::S, 0, nullptr>::v == 2);

// 4. NTTP deduced through a class-template wrapper.
template <void *P> struct Wrap {};
template <class T, class W> struct CPW { static constexpr int v = 1; };
template <class T, I *P> struct CPW<T, Wrap<P>> { static constexpr int v = 2; };
static_assert(CPW<n::S, Wrap<nullptr>>::v == 1);

template <class T, class W> struct CPWOk { static constexpr int v = 1; };
template <class T, OK *P> struct CPWOk<T, Wrap<P>> { static constexpr int v = 2; };
static_assert(CPWOk<n::S, Wrap<nullptr>>::v == 2);

// 5. Variable template partial specialization with NTTP `I *P` / `OK *P`.
template <class T, void *P = nullptr> constexpr int vp = 1;
template <class T, I *P> constexpr int vp<T *, P> = 2;
static_assert(vp<n::S *> == 1);
static_assert(vp<n::S *, nullptr> == 1);

template <class T, void *P = nullptr> constexpr int vp_ok = 1;
template <class T, OK *P> constexpr int vp_ok<T *, P> = 2;
static_assert(vp_ok<n::S *> == 2);
static_assert(vp_ok<n::S *, nullptr> == 2);

template <class T, class W> constexpr int vpw = 1;
template <class T, I *P> constexpr int vpw<T, Wrap<P>> = 2;
static_assert(vpw<n::S, Wrap<nullptr>> == 1);

template <class T, class W> constexpr int vpw_ok = 1;
template <class T, OK *P> constexpr int vpw_ok<T, Wrap<P>> = 2;
static_assert(vpw_ok<n::S, Wrap<nullptr>> == 2);

// 6. Pack NTTP in class and variable template partial specializations
// (non-empty `Nope` pack and empty/non-empty `X` packs; empty `Nope` packs
// are covered in `cwg1558-partial-spec-head-pack.cpp`).
template <class T, void *...Ps> struct CPP { static constexpr int v = 1; };
template <class T, I *...Ps> struct CPP<T *, Ps...> { static constexpr int v = 2; };
static_assert(CPP<n::S *, nullptr>::v == 1);

template <class T, void *...Ps> struct CPPOk { static constexpr int v = 1; };
template <class T, OK *...Ps> struct CPPOk<T *, Ps...> { static constexpr int v = 2; };
static_assert(CPPOk<n::S *>::v == 2);
static_assert(CPPOk<n::S *, nullptr>::v == 2);
static_assert(CPPOk<n::S *, nullptr, nullptr>::v == 2);

template <class T, void *...Ps> constexpr int vpp = 1;
template <class T, I *...Ps> constexpr int vpp<T *, Ps...> = 2;
static_assert(vpp<n::S *, nullptr> == 1);

template <class T, void *...Ps> constexpr int vpp_ok = 1;
template <class T, OK *...Ps> constexpr int vpp_ok<T *, Ps...> = 2;
static_assert(vpp_ok<n::S *> == 2);
static_assert(vpp_ok<n::S *, nullptr> == 2);

// 7. Member class and variable template partial specializations (non-template
// host and class-template host).
struct Host {
  template <class T, void *P = nullptr> struct MC { static constexpr int v = 1; };
  template <class T, I *P> struct MC<T *, P> { static constexpr int v = 2; };

  template <class T, void *P = nullptr> struct MCOk { static constexpr int v = 1; };
  template <class T, OK *P> struct MCOk<T *, P> { static constexpr int v = 2; };

  template <class T, void *P = nullptr> static constexpr int mv = 1;
  template <class T, I *P> static constexpr int mv<T *, P> = 2;

  template <class T, void *P = nullptr> static constexpr int mv_ok = 1;
  template <class T, OK *P> static constexpr int mv_ok<T *, P> = 2;
};
static_assert(Host::MC<n::S *>::v == 1);
static_assert(Host::MCOk<n::S *>::v == 2);
static_assert(Host::mv<n::S *> == 1);
static_assert(Host::mv_ok<n::S *> == 2);

template <class U>
struct HostT {
  template <class T, void *P = nullptr> struct MC { static constexpr int v = 1; };
  template <class T, I *P> struct MC<T *, P> { static constexpr int v = 2; };

  template <class T, void *P = nullptr> struct MCOk { static constexpr int v = 1; };
  template <class T, OK *P> struct MCOk<T *, P> { static constexpr int v = 2; };

  template <class T, void *P = nullptr> static constexpr int mv = 1;
  template <class T, I *P> static constexpr int mv<T *, P> = 2;

  template <class T, void *P = nullptr> static constexpr int mv_ok = 1;
  template <class T, OK *P> static constexpr int mv_ok<T *, P> = 2;
};
static_assert(HostT<int>::MC<n::S *>::v == 1);
static_assert(HostT<int>::MCOk<n::S *>::v == 2);
static_assert(HostT<int>::mv<n::S *> == 1);
static_assert(HostT<int>::mv_ok<n::S *> == 2);

template <class T>
struct OuterT {
  template <class U, void *P = nullptr> struct MCOk { static constexpr int v = 1; };
  template <class U, OK *P> struct MCOk<U *, P> { static constexpr int v = 2; };
};
static_assert(OuterT<n::S>::MCOk<int *>::v == 2);

// 8. Pointer-to-member NTTP, constrained partial specs, SFINAE before
// constraints, and forward-declared partial specs.
struct M { int f; };
template <class T, int M::*P = &M::f> struct CPM { static constexpr int v = 1; };
template <class T, first_t<int, typename T::Nope> M::*P> struct CPM<T *, P> { static constexpr int v = 2; };
static_assert(CPM<n::S *>::v == 1);

template <class T, int M::*P = &M::f> struct CPMOk { static constexpr int v = 1; };
template <class T, first_t<int, typename T::X> M::*P> struct CPMOk<T *, P> { static constexpr int v = 2; };
static_assert(CPMOk<n::S *>::v == 2);

template <class T> concept Any = true;
template <class T, void *P = nullptr> struct CPC { static constexpr int v = 1; };
template <class T, I *P> requires Any<T> struct CPC<T, P> { static constexpr int v = 2; };
static_assert(CPC<n::S>::v == 1);

template <class T, void *P = nullptr> struct CPCOk { static constexpr int v = 1; };
template <class T, OK *P> requires Any<T> struct CPCOk<T, P> { static constexpr int v = 2; };
static_assert(CPCOk<n::S>::v == 2);

template <class T> concept HardError = sizeof(typename T::HardErr) > 0;
template <class T, void *P = nullptr> struct SC { static constexpr int v = 1; };
template <class T, I *P> requires HardError<T> struct SC<T *, P> { static constexpr int v = 2; };
static_assert(SC<n::S *>::v == 1);

template <class T, void *P = nullptr> struct Fwd { static constexpr int v = 1; };
template <class T, I *P> struct Fwd<T *, P>;
template <class T, I *P> struct Fwd<T *, P> { static constexpr int v = 2; };
static_assert(Fwd<n::S *>::v == 1);

template <class T, void *P = nullptr> struct FwdOk { static constexpr int v = 1; };
template <class T, OK *P> struct FwdOk<T *, P>;
template <class T, OK *P> struct FwdOk<T *, P> { static constexpr int v = 2; };
static_assert(FwdOk<n::S *>::v == 2);

// 9. Partial ordering between two partial specializations with `void_t` NTTPs.
template <class T> struct Box { struct X {}; };
template <class T> struct Tag {};
template <class T, void *P = nullptr> struct Ord1 { static constexpr int v = 1; };
template <class T, OK *P> struct Ord1<Tag<T>, P> { static constexpr int v = 2; };
template <class T, void *P> struct Ord1<Tag<Box<T>>, P> { static constexpr int v = 3; };
static_assert(Ord1<Tag<Box<int>>>::v == 3);

template <class T, void *P = nullptr> struct Ord2 { static constexpr int v = 1; };
template <class T, OK *P> struct Ord2<Tag<T>, P> { static constexpr int v = 2; };
template <class T, OK *P> struct Ord2<Tag<Box<T>>, P> { static constexpr int v = 3; };
static_assert(Ord2<Tag<Box<n::S>>>::v == 3);

template <class T> struct MaybeBox {};
template <> struct MaybeBox<n::S> { struct X {}; };
template <class T, void *P = nullptr> struct Ord3 { static constexpr int v = 1; };
template <class T, OK *P> struct Ord3<Tag<T>, P> { static constexpr int v = 2; };
template <class T, void *P> struct Ord3<Tag<MaybeBox<T>>, P> { static constexpr int v = 3; };
static_assert(Ord3<Tag<MaybeBox<n::S>>>::v == 3);

template <class T, void *P = nullptr> constexpr int vo = 1;
template <class T, OK *P> constexpr int vo<Tag<T>, P> = 2;
template <class T, void *P> constexpr int vo<Tag<Box<T>>, P> = 3;
static_assert(vo<Tag<Box<int>>> == 3);
