// [dcl.attr.deprecated]/4, [temp.inst], [class.friend] (WP-4982):
// Instantiating a class template carries `deprecated` / `unavailable`
// attributes onto its member class declarations and member class template
// patterns (matching clang `TemplateDeclInstantiator::VisitCXXRecordDecl`),
// while elaborated-type-specifier class template-ids and unqualified friend
// class tags diagnose availability on the named class or specialization.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 166:25 warning "'I<char>' is deprecated: in"
//@ diag: 135:30 note "'I<char>' has been explicitly marked deprecated here"
//@ diag: 167:34 warning "'I<char>' is deprecated: in"
//@ diag: 135:30 note "'I<char>' has been explicitly marked deprecated here"
//@ diag: 168:25 warning "'N' is deprecated: nc"
//@ diag: 136:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 169:18 warning "'N' is deprecated: nc"
//@ diag: 136:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 171:9 warning "'N' is deprecated: nc"
//@ diag: 136:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 172:9 warning "'I<char>' is deprecated: in"
//@ diag: 135:30 note "'I<char>' has been explicitly marked deprecated here"
//@ diag: 180:20 warning "'I<char>' is deprecated: pin"
//@ diag: 176:30 note "'I<char>' has been explicitly marked deprecated here"
//@ diag: 181:29 warning "'I<char>' is deprecated: pin"
//@ diag: 176:30 note "'I<char>' has been explicitly marked deprecated here"
//@ diag: 182:20 warning "'N' is deprecated: pnc"
//@ diag: 177:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 183:13 warning "'N' is deprecated: pnc"
//@ diag: 177:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 185:4 warning "'N' is deprecated: pnc"
//@ diag: 177:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 186:4 warning "'I<char>' is deprecated: pin"
//@ diag: 176:30 note "'I<char>' has been explicitly marked deprecated here"
//@ diag: 192:17 warning "'D' is deprecated: d"
//@ diag: 189:10 note "'D' has been explicitly marked deprecated here"
//@ diag: 193:10 warning "'D' is deprecated: d"
//@ diag: 189:10 note "'D' has been explicitly marked deprecated here"
//@ diag: 194:17 warning "'DT<int>' is deprecated: dt"
//@ diag: 190:28 note "'DT<int>' has been explicitly marked deprecated here"
//@ diag: 195:10 warning "'DT<int>' is deprecated: dt"
//@ diag: 190:28 note "'DT<int>' has been explicitly marked deprecated here"
//@ diag: 197:8 warning "'D' is deprecated: d"
//@ diag: 189:10 note "'D' has been explicitly marked deprecated here"
//@ diag: 198:8 warning "'DT<int>' is deprecated: dt"
//@ diag: 190:28 note "'DT<int>' has been explicitly marked deprecated here"
//@ diag: 199:8 warning "'DT<int>' is deprecated: dt"
//@ diag: 190:28 note "'DT<int>' has been explicitly marked deprecated here"
//@ diag: 204:19 warning "'L' is deprecated: loc"
//@ diag: 202:12 note "'L' has been explicitly marked deprecated here"
//@ diag: 205:12 warning "'L' is deprecated: loc"
//@ diag: 202:12 note "'L' has been explicitly marked deprecated here"
//@ diag: 211:29 warning "'I<char>' is deprecated: in"
//@ diag: 215:12 note "in instantiation of template class 'ST<O<int>>' requested here"
//@ diag: 135:30 note "'I<char>' has been explicitly marked deprecated here"
//@ diag: 212:31 warning "'I<char>' is deprecated: in"
//@ diag: 135:30 note "'I<char>' has been explicitly marked deprecated here"
//@ diag: 218:9 warning "'NFwd' is deprecated: nfwd"
//@ diag: 137:12 note "'NFwd' has been explicitly marked deprecated here"
//@ diag: 219:9 warning "'NDef' is deprecated: ndef"
//@ diag: 139:12 note "'NDef' has been explicitly marked deprecated here"
//@ diag: 220:9 warning "'NFirst' is deprecated: nfirst"
//@ diag: 140:12 note "'NFirst' has been explicitly marked deprecated here"
//@ diag: 221:9 warning "'NBoth' is deprecated: nboth2"
//@ diag: 143:12 note "'NBoth' has been explicitly marked deprecated here"
//@ diag: 222:9 warning "'NOol' is deprecated: nfwd_ool"
//@ diag: 144:12 note "'NOol' has been explicitly marked deprecated here"
//@ diag: 223:9 warning "'NOol' is deprecated: nfwd_ool"
//@ diag: 144:12 note "'NOol' has been explicitly marked deprecated here"
//@ diag: 224:9 warning "'NOol' is deprecated: nfwd_ool"
//@ diag: 144:12 note "'NOol' has been explicitly marked deprecated here"
//@ diag: 225:31 warning "'NOol' is deprecated: nfwd_ool"
//@ diag: 144:12 note "'NOol' has been explicitly marked deprecated here"
//@ diag: 226:31 warning "'NAlign' is deprecated: nalign"
//@ diag: 145:36 note "'NAlign' has been explicitly marked deprecated here"
//@ diag: 228:9 warning "'IAlign<void>' is deprecated: ialign"
//@ diag: 147:41 note "'IAlign<void>' has been explicitly marked deprecated here"
//@ diag: 229:9 warning "'IFwd<char>' is deprecated: ifwd"
//@ diag: 148:30 note "'IFwd<char>' has been explicitly marked deprecated here"
//@ diag: 230:9 warning "'IFwd<char>' is deprecated: ifwd"
//@ diag: 148:30 note "'IFwd<char>' has been explicitly marked deprecated here"
//@ diag: 231:9 warning "'IFwd<char>' is deprecated: ifwd"
//@ diag: 148:30 note "'IFwd<char>' has been explicitly marked deprecated here"
//@ diag: 232:9 warning "'IFwd2<char>' is deprecated: ifwd2"
//@ diag: 149:30 note "'IFwd2<char>' has been explicitly marked deprecated here"
//@ diag: 233:9 warning "'IFwd2<char>' is deprecated: ifwd2"
//@ diag: 149:30 note "'IFwd2<char>' has been explicitly marked deprecated here"
//@ diag: 234:9 warning "'IFwd2<char>' is deprecated: ifwd2"
//@ diag: 149:30 note "'IFwd2<char>' has been explicitly marked deprecated here"
//@ diag: 235:31 warning "'IFwd2<char>' is deprecated: ifwd2"
//@ diag: 149:30 note "'IFwd2<char>' has been explicitly marked deprecated here"
//@ diag: 236:9 warning "'GN' is deprecated: gnu_n"
//@ diag: 150:25 note "'GN' has been explicitly marked deprecated here"
//@ diag: 237:9 warning "'GI<char>' is deprecated: gnu_i"
//@ diag: 151:43 note "'GI<char>' has been explicitly marked deprecated here"
//@ diag: 240:14 warning "'Inner' is deprecated: inner"
//@ diag: 153:14 note "'Inner' has been explicitly marked deprecated here"
//@ diag: 241:14 warning "'InnerT<char>' is deprecated: inner_t"
//@ diag: 154:32 note "'InnerT<char>' has been explicitly marked deprecated here"
//@ diag: 243:30 warning "'Inner' is deprecated: inner"
//@ diag: 153:14 note "'Inner' has been explicitly marked deprecated here"
//@ diag: 244:30 warning "'InnerT<char>' is deprecated: inner_t"
//@ diag: 154:32 note "'InnerT<char>' has been explicitly marked deprecated here"
//@ diag: 245:39 warning "'InnerT<char>' is deprecated: inner_t"
//@ diag: 154:32 note "'InnerT<char>' has been explicitly marked deprecated here"
//@ diag: 250:9 warning "'Cwg<short>' is deprecated: cwg727"
//@ diag: 157:23 note "'Cwg<short>' has been explicitly marked deprecated here"
//@ diag: 253:25 warning "'Cwg<short>' is deprecated: cwg727"
//@ diag: 157:23 note "'Cwg<short>' has been explicitly marked deprecated here"
//@ diag: 261:12 warning "'N' is deprecated: nc"
//@ diag: 136:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 267:1 warning "'TQ<int *>' is deprecated: prim"
//@ diag: 265:28 note "'TQ<int *>' has been explicitly marked deprecated here"
//@ diag: 268:1 warning "'TQ<int *>' is deprecated: prim"
//@ diag: 265:28 note "'TQ<int *>' has been explicitly marked deprecated here"
//@ diag: 269:1 warning "'TQ<int *>' is deprecated: prim"
//@ diag: 265:28 note "'TQ<int *>' has been explicitly marked deprecated here"
//@ diag: 297:17 warning "'DepO<int>' is deprecated: outer"
//@ diag: 292:28 note "'DepO<int>' has been explicitly marked deprecated here"
//@ diag: 298:17 warning "'DepO<int>' is deprecated: outer"
//@ diag: 292:28 note "'DepO<int>' has been explicitly marked deprecated here"
//@ diag: 299:17 warning "'DepO<int>' is deprecated: outer"
//@ diag: 292:28 note "'DepO<int>' has been explicitly marked deprecated here"
//@ diag: 300:10 warning "'DepO<int>' is deprecated: outer"
//@ diag: 292:28 note "'DepO<int>' has been explicitly marked deprecated here"
//@ diag: 302:1 warning "'DepO<int>' is deprecated: outer"
//@ diag: 292:28 note "'DepO<int>' has been explicitly marked deprecated here"
//@ diag: 303:1 warning "'DepO<int>' is deprecated: outer"
//@ diag: 292:28 note "'DepO<int>' has been explicitly marked deprecated here"
//@ diag: 307:18 warning "'Base' is deprecated: base"
//@ diag: 306:10 note "'Base' has been explicitly marked deprecated here"
//@ diag: 315:17 warning "'D' is deprecated: d"
//@ diag: 189:10 note "'D' has been explicitly marked deprecated here"
//@ diag: 316:17 warning "'DT<int>' is deprecated: dt"
//@ diag: 190:28 note "'DT<int>' has been explicitly marked deprecated here"
template<class T> struct O {
  template<class U> struct [[deprecated("in")]] I {};
  struct [[deprecated("nc")]] N {};
  struct [[deprecated("nfwd")]] NFwd;
  struct NDef;
  struct [[deprecated("ndef")]] NDef {};
  struct [[deprecated("nfirst")]] NFirst;
  struct NFirst {};
  struct [[deprecated("nboth1")]] NBoth;
  struct [[deprecated("nboth2")]] NBoth {};
  struct [[deprecated("nfwd_ool")]] NOol;
  struct alignas(alignof(T) * 4) [[deprecated("nalign")]] NAlign { char c; };
  struct alignas(T) NIncomplete {};
  template<class U> struct alignas(U) [[deprecated("ialign")]] IAlign {};
  template<class U> struct [[deprecated("ifwd")]] IFwd;
  template<class U> struct [[deprecated("ifwd2")]] IFwd2;
  struct __attribute__((deprecated("gnu_n"))) GN {};
  template<class U> struct __attribute__((deprecated("gnu_i"))) GI {};
  struct Mid {
    struct [[deprecated("inner")]] Inner {};
    template<class U> struct [[deprecated("inner_t")]] InnerT {};
  };
  template<class U> struct Cwg {};
  template<> struct [[deprecated("cwg727")]] Cwg<short> {};
  template<> struct [[deprecated("cwg727_fwd")]] Cwg<long>;
};
template<class T> struct alignas(16) [[deprecated("nool_ignored")]] O<T>::NOol { char c; };
template<class T> template<class U> struct O<T>::IFwd {};
template<class T> template<class U> struct alignas(16) [[deprecated("iool_ignored")]] O<T>::IFwd2 { char c; };

// Core repro: all 6 forms through a class template specialization.
struct S {
  friend struct O<int>::I<char>;
  friend struct O<int>::template I<char>;
  friend struct O<int>::N;
  friend O<int>::N;
};
O<int>::N a;
O<int>::I<char> c;

// Same forms through a non-template outer class.
struct P {
  template<class U> struct [[deprecated("pin")]] I {};
  struct [[deprecated("pnc")]] N {};
};
struct SP {
  friend struct P::I<char>;
  friend struct P::template I<char>;
  friend struct P::N;
  friend P::N;
};
P::N pa;
P::I<char> pc;

// Unqualified friend tags and elaborated template-id references.
struct [[deprecated("d")]] D {};
template<class T> struct [[deprecated("dt")]] DT {};
struct SU {
  friend struct D;
  friend D;
  friend struct DT<int>;
  friend DT<int>;
};
struct D u1;
struct DT<int> u2;
struct DT<int>* u2p;

void local_friend_fn() {
  struct [[deprecated("loc")]] L {};
  struct SL {
    friend struct L;
    friend L;
  };
}

// Dependent friend template-id and elaborated tag.
template<class T> struct ST {
  friend struct T::template I<char>;
  friend typename T::template I<char>;
  friend struct T::N;
};
ST<O<int>> st;

// Redeclarations, out-of-line definitions, alignas coexistence, GNU spelling.
O<int>::NFwd* r1;
O<int>::NDef* r2;
O<int>::NFirst* r3;
O<int>::NBoth* r4;
O<int>::NOol* r5a;
O<int>::NOol r5b;
O<int>::NOol* r5c;
static_assert(alignof(O<int>::NOol) == 16);
static_assert(alignof(O<int>::NAlign) == 16);
O<void>::NIncomplete* r6;
O<int>::IAlign<void>* r7;
O<int>::IFwd<char>* r8a;
O<int>::IFwd<char> r8b;
O<int>::IFwd<char>* r8c;
O<int>::IFwd2<char>* r9a;
O<int>::IFwd2<char> r9b;
O<int>::IFwd2<char>* r9c;
static_assert(alignof(O<int>::IFwd2<char>) == 16);
O<int>::GN* r10;
O<int>::GI<char>* r11;

// Nested member class and member class template inside a member class.
O<int>::Mid::Inner* nm1;
O<int>::Mid::InnerT<char>* nm2;
struct SNM {
  friend struct O<int>::Mid::Inner;
  friend struct O<int>::Mid::InnerT<char>;
  friend struct O<int>::Mid::template InnerT<char>;
};

// CWG 727 in-class explicit specialization (defined warns; forward-declared does not).
O<int>::Cwg<int> cwg0;
O<int>::Cwg<short> cwg1;
O<int>::Cwg<long>* cwg2;
struct SCwg {
  friend struct O<int>::Cwg<short>;
  friend struct O<int>::Cwg<long>;
};

// Explicit specialization of member class inherits deprecation; explicit
// specialization of member class template does not.
template<> struct O<double>::N {};
template<> template<> struct O<double>::I<char> {};
O<double>::N es_n;
O<double>::I<char> es_i;

// Primary deprecated + plain partial specialization keeps deprecation after instantiation.
template<class T> struct [[deprecated("prim")]] TQ {};
template<class T> struct TQ<T*> {};
TQ<int*>* tq1;
TQ<int*> tq2;
TQ<int*>* tq3;

// Explicit instantiations emit no deprecation warning.
extern template struct O<long>::N;
template struct O<long>::N;
extern template struct O<long>::I<char>;
template struct O<long>::I<char>;

// Deprecated context suppression (including delayed decl-specifiers and friend tags).
[[deprecated]] O<int>::N sup1;
[[deprecated]] O<int>::I<char> sup2;
[[deprecated]] struct O<int>::N sup3;
[[deprecated]] struct O<int>::I<char> sup4;
struct [[deprecated]] DepS {
  friend struct O<int>::I<char>;
  friend struct O<int>::template I<char>;
  friend struct O<int>::N;
  friend O<int>::N;
  O<int>::N m1;
  O<int>::I<char> m2;
};

// Deprecated outer class template warns on the outer specialization.
template<class T> struct [[deprecated("outer")]] DepO {
  template<class U> struct I {};
  struct N {};
};
struct SDepO {
  friend struct DepO<int>::I<char>;
  friend struct DepO<int>::template I<char>;
  friend struct DepO<int>::N;
  friend DepO<int>::N;
};
DepO<int>::N do1;
DepO<int>::I<char> do2;

// Injected-class-name friend tags are not diagnosed.
struct [[deprecated("base")]] Base {};
struct Derived : Base {
  friend struct Base;
  friend Base;
  friend struct Derived::Base;
};

// Non-dependent friends in a class template warn once at the pattern.
template<class T> struct NonDepF {
  friend struct D;
  friend struct DT<int>;
};
NonDepF<int> ndf1;
NonDepF<char> ndf2;
