// The forms real code needs, as static data members of class templates:
// all plain but `ops`, a table of objects with a constructor, and nothing
// to destroy. Same evidence as plain.cpp. Every member and variable
// template has at least two instantiations in `use`.
// `//= name word` names the expected word of variable `name`.
template <class T> struct FlagHelper { static bool flag; };
template <class T> bool FlagHelper<T>::flag = false;              //= flag yes
template <class T> struct WithParameter { static const T *parameter; };
template <class T> const T *WithParameter<T>::parameter = nullptr; //= parameter yes
struct AnyBox { template <class T> struct TypeTag { static char id; }; };
template <class T> char AnyBox::TypeTag<T>::id = 1;               //= id yes
template <class T> struct Registry { struct node { node *next; }; static node *head, *tail; };
template <class T> typename Registry<T>::node *Registry<T>::head = nullptr; //= head yes
template <class T> typename Registry<T>::node *Registry<T>::tail = nullptr; //= tail yes
template <class R> struct FunctionBase {
  struct alignas(8) Table { R (*call)(void *); void (*move)(void *, void *); void (*destroy)(void *); };
  template <class C> static R call_impl(void *c) { return (*static_cast<C *>(c))(); }
  template <class C> static void move_impl(void *to, void *from) noexcept { *static_cast<C *>(to) = *static_cast<C *>(from); }
  template <class C> static void destroy_impl(void *c) noexcept { static_cast<C *>(c)->~C(); }
  template <class C, bool Trivial = false> struct Holder { static Table callbacks; };
  template <class C> struct Holder<C, true> { static R (*one)(void *); };
};
template <class R> template <class C, bool Trivial>
typename FunctionBase<R>::Table FunctionBase<R>::Holder<C, Trivial>::callbacks = { //= callbacks yes
    &call_impl<C>, &move_impl<C>, &destroy_impl<C>};
template <class R> template <class C>
R (*FunctionBase<R>::Holder<C, true>::one)(void *) = &call_impl<C>; //= one yes
struct Three { int operator()() { return 3; } };
struct Four { int operator()() { return 4; } };
// The table as a static member template, of a class template with a pack.
template <class R, class... A> struct FunctionPack {
  struct Table { R (*call)(void *, A...); void (*move)(void *, void *); void (*destroy)(void *); };
  template <class C> static R call_impl(void *c, A...) { return (*static_cast<C *>(c))(); }
  template <class C> static void move_impl(void *to, void *from) noexcept { *static_cast<C *>(to) = *static_cast<C *>(from); }
  template <class C> static void destroy_impl(void *c) noexcept { static_cast<C *>(c)->~C(); }
  template <class C> static Table member_template;        //= member_template yes
};
template <class R, class... A> template <class C>
typename FunctionPack<R, A...>::Table FunctionPack<R, A...>::member_template = {
    &call_impl<C>, &move_impl<C>, &destroy_impl<C>};
// One function address, the rest filled with zeros.
template <class T> struct Partly {
  struct Table { void (*first)(); void (*second)(); int third; T *fourth[3]; };
  static void f();
  static Table one_address;
};
template <class T> typename Partly<T>::Table Partly<T>::one_address = {&f}; //= one_address yes
template <class T> void Partly<T>::f() {}
// A generic closure without captures.
template <class T> inline auto of_type = [](auto x) { return x; }; //= of_type yes

template <class T> struct W {
  enum E { A, B = 7 };
  static E e;
  static const int npos = -1;                                     //= npos yes
  static const int in_class = 4;
  static int n;
  static T zero;
  static int size;
  static inline int defined_in_class = 6;                         //= defined_in_class yes
};
template <class T> typename W<T>::E W<T>::e = W<T>::B;            //= e yes
template <class T> const int W<T>::npos;
template <class T> int W<T>::n = W<T>::in_class + 1;              //= n yes
template <class T> T W<T>::zero;                                  //= zero yes
template <class T> int W<T>::size = sizeof(T);                    //= size yes
template <int N, int *P> struct V { static int v; static int *p; };
template <int N, int *P> int V<N, P>::v = N;                      //= v yes
template <int N, int *P> int *V<N, P>::p = P;                     //= p yes
int target;                                                       //= target yes
template <class T> T variable = 5;                                //= variable yes
template <class... T> int count = sizeof...(T);                   //= count yes

struct Nested { int m; };
template <class M> struct MapTest { static typename M::key *key_pointer; static const typename M::value *value_pointer; };
template <class M> typename M::key *MapTest<M>::key_pointer = nullptr;     //= key_pointer yes
template <class M> const typename M::value *MapTest<M>::value_pointer = nullptr; //= value_pointer yes
struct IntMap { typedef int key; typedef Nested value; };
struct LongMap { typedef Nested *key; typedef long value; };
template <class T> struct RegionBase { enum PrintStyle { PrintNone, PrintAll }; };
template <class T> struct RegionPass { static typename RegionBase<T>::PrintStyle style; };
template <class T> typename RegionBase<T>::PrintStyle RegionPass<T>::style = RegionBase<T>::PrintNone; //= style yes
struct Op { const char *name; int kind; constexpr Op(const char *n, int k) : name(n), kind(k) {} };
template <class T> struct Parser { static const Op ops[]; static const unsigned long op_count; };
template <class T> const Op Parser<T>::ops[] = {{"a", 1}, {"b", 2}, {"c", 3}}; //= ops other
template <class T> const unsigned long Parser<T>::op_count = sizeof(ops) / sizeof(ops[0]); //= op_count yes
const void *use[] = {                                             //= use other
    &FlagHelper<int>::flag, &FlagHelper<Nested>::flag,
    &WithParameter<int>::parameter, &WithParameter<Nested>::parameter,
    &AnyBox::TypeTag<int>::id, &AnyBox::TypeTag<Nested *>::id,
    &Registry<int>::head, &Registry<long>::head, &Registry<int>::tail, &Registry<long>::tail,
    &FunctionBase<int>::Holder<Three>::callbacks, &FunctionBase<long>::Holder<Four>::callbacks,
    &FunctionBase<int>::Holder<Three, true>::one, &FunctionBase<long>::Holder<Four, true>::one,
    &FunctionPack<int>::member_template<Three>, &FunctionPack<long, int, char>::member_template<Four>,
    &Partly<int>::one_address, &Partly<Nested>::one_address, &of_type<int>, &of_type<Nested>,
    &W<int>::e, &W<short>::e, &W<int>::npos, &W<short>::npos, &W<int>::n, &W<short>::n,
    &W<int>::zero, &W<Nested *>::zero, &W<int>::size, &W<Nested *>::size,
    &W<int>::defined_in_class, &W<short>::defined_in_class,
    &V<3, &target>::v, &V<-4, nullptr>::v, &V<3, &target>::p, &V<-4, nullptr>::p,
    &MapTest<IntMap>::key_pointer, &MapTest<LongMap>::key_pointer,
    &MapTest<IntMap>::value_pointer, &MapTest<LongMap>::value_pointer,
    &RegionPass<int>::style, &RegionPass<long>::style,
    &Parser<int>::op_count, &Parser<long>::op_count,
    &variable<long>, &variable<short>, &count<int, char>, &count<>};
