// WP-5081. Indirect reads must follow the loaded object, including
// a specialization already evaluated before the consumer was parsed.
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(WORLD)); };
template <class T, T V> struct IC { static constexpr T value = V; };
inline constexpr bool vb = noexcept(W<long>());
inline constexpr const bool *pv = &vb;
inline constexpr const bool &rv = vb;
constexpr bool read_ptr(const bool *p) { return *p; }
template <class T> struct ST { static constexpr bool value = *pv && sizeof(T); };
template <class T> struct SR { static constexpr bool value = rv && sizeof(T); };
template <const bool *P> struct PP { static constexpr bool value = *P; };
template <const bool &R> struct RR { static constexpr bool value = R; };
template <class T> inline constexpr bool vt = *pv && sizeof(T);
template <class T> inline constexpr bool vr = rv && sizeof(T);
// Integral const initializers are folded and cached without constexpr.
template <class T> inline const bool ct = *pv && sizeof(T);
template <class T> inline const bool cr = rv && sizeof(T);
inline constexpr bool c5 = ST<char>::value;
template <class T> struct Cold { static constexpr bool value = *pv && sizeof(T); };
template <class T> struct Discard { static constexpr bool value = false && *pv && sizeof(T); };

// Consumer
template <class T> using Type = decltype((T{}, vb));
template <class T> using Address = IC<const bool *, sizeof(T) ? &vb : nullptr>;
template <class T> using Value = IC<bool, sizeof(T) ? vb : false>;
template <class T> using Indirect = IC<bool, read_ptr(sizeof(T) ? pv : nullptr)>;
template <class T> using Ptr = IC<bool, ST<T>::value>;
template <class T> using Ref = IC<bool, SR<T>::value>;
template <class T> using PtrArg = IC<bool, PP<sizeof(T) ? &vb : nullptr>::value>;
template <class T> using RefArg = IC<bool, RR<(sizeof(T) ? vb : vb)>::value>;
template <class T> using Var = IC<bool, vt<T>>;
template <class T> using VarRef = IC<bool, vr<T>>;
template <class T> using ConstPtr = IC<bool, ct<T>>;
template <class T> using ConstRef = IC<bool, cr<T>>;
template <class T> using Chain = IC<bool, sizeof(T) ? c5 : false>;
template <class T> using Warm = IC<bool, sizeof(T) ? ST<char>::value : false>;
template <class T> using MemberAddress = IC<const bool *, sizeof(T) ? &ST<T>::value : nullptr>;
template <class T> using MemberType = decltype((T{}, ST<T>::value));

static_assert(__is_same(Type<int>, const bool &) && Address<int>::value == &vb);
static_assert(Value<int>::value == __is_same(WORLD, long));
static_assert(Indirect<int>::value == Value<int>::value);
static_assert(Ptr<int>::value == Value<int>::value);
static_assert(Ref<int>::value == Value<int>::value);
static_assert(PtrArg<int>::value == Value<int>::value);
static_assert(RefArg<int>::value == Value<int>::value);
static_assert(Var<int>::value == Value<int>::value);
static_assert(VarRef<int>::value == Value<int>::value);
static_assert(ConstPtr<int>::value == Value<int>::value);
static_assert(ConstRef<int>::value == Value<int>::value);
static_assert(Chain<int>::value == Value<int>::value);
static_assert(Warm<int>::value == Value<int>::value);
static_assert(MemberAddress<int>::value == &ST<int>::value);
static_assert(__is_same(MemberType<int>, const bool &));

// The first query instantiates Cold<int> but only takes the address. The
// following key loads through it. An unevaluated branch never loads vb.
template <class T> using ColdAddress = IC<const bool *, sizeof(T) ? &Cold<T>::value : nullptr>;
static_assert(ColdAddress<int>::value == &Cold<int>::value);
template <class T> using Later = IC<bool, *ColdAddress<T>::value>;
static_assert(Later<int>::value == Value<int>::value);
template <class T> using Dead = IC<bool, Discard<T>::value>;
static_assert(!Dead<int>::value);
