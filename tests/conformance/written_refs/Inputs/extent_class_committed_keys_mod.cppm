export module extent_class_committed_keys_mod;
export template <class T, T V> struct IC { static constexpr T value = V; };
export template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
export template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
export struct Meta { static constexpr int v = 1; };
export struct Other { static constexpr int v = 2; };
export template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
export template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
export template <class T> using NX = typename TrB<T>::type;
export template <class T> using NC = typename TrBC<T>::type;
export struct Y { using t = NX<long>; static constexpr int s = 7; };
export struct YC { using t = NC<long>; static constexpr int s = 7; };
export struct N { struct In { using t = NX<long>; }; static constexpr int s = 7; };
export template <class U> struct CD { using t = NX<U>; static constexpr int s = 7; };
export template <class U> struct CN { using t = NX<long>; static constexpr int s = 7; };
export template <class U> struct CDC { using t = NC<U>; static constexpr int s = 7; };
export namespace n1 { struct Tag {}; }
export template <class T> auto p1(T t) -> decltype(f1(t), 0) { return 0; }
export constexpr long p1(...) { return 1; }
export template <class U> using LA = IC<long, p1(U{})>;
export struct L1 { using t = LA<n1::Tag>; static constexpr long o = 3; };
export template <class U> struct LD { using t = LA<U>; static constexpr long o = 3; };
export using ld = LD<n1::Tag>;
export constexpr long ldo = ld::o;
export namespace n1 { int f1(Tag); }
export long x1 = p1(n1::Tag{});
