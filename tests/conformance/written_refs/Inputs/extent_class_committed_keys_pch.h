template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta { static constexpr int v = 1; };
struct Other { static constexpr int v = 2; };
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
template <class T> using NX = typename TrB<T>::type;
template <class T> using NX1 = typename TrB<T>::type;
template <class T> using NX2 = typename TrB<T>::type;
template <class T> using NX3 = typename TrB<T>::type;
template <class T> using NX4 = typename TrB<T>::type;
template <class T> using NX5 = typename TrB<T>::type;
template <class T> using NC = typename TrBC<T>::type;
struct Y { using t = NX<long>; static constexpr int s = 7; };
struct YC { using t = NC<long>; static constexpr int s = 7; };
using o1pre = NX1<long>;
struct O1 { using t = NX1<long>; };
struct O2 { using t = NX2<long>; };
using o2post = NX2<long>;
struct O3 { using t = NX<long>; };
using oc1pre = NC<int>;
struct OC1 { using t = NC<int>; };
struct N { struct In { using t = NX3<long>; }; static constexpr int s = 7; };
struct NCl { struct In { using t = NC<long>; }; static constexpr int s = 7; };
struct Q { struct In; static constexpr int s = 7; };
struct Q::In { using t = NX3<long>; };
template <class U> struct CD { using t = NX4<U>; static constexpr int s = 7; };
template <class U> struct CE { using t = NX4<U>; static constexpr int s = 7; };
template <class U> struct CN { using t = NX5<long>; static constexpr int s = 7; };
template <class U> struct CI { struct In { using t = NX4<U>; }; };
template <class U> struct CDC { using t = NC<U>; static constexpr int s = 7; };
template <class U> struct CNC { using t = NC<long>; static constexpr int s = 7; };
template <class T, T V> struct IL { static constexpr T value = V; };
namespace n1 { struct Tag {}; }
template <class T> auto p1(T t) -> decltype(f1(t), 0) { return 0; }
constexpr long p1(...) { return 1; }
template <class U> using LA = IL<long, p1(U{})>;
struct L1 { using t = LA<n1::Tag>; static constexpr long o = 3; };
struct L2 { struct In { using t = LA<n1::Tag>; }; static constexpr long o = 3; };
template <class U> struct LD { using t = LA<U>; static constexpr long o = 3; };
struct L3 { using t = LA<n1::Tag>; };
namespace n2 { struct Tag {}; }
template <class T> auto p2(T t) -> decltype(f2(t), 0) { return 0; }
constexpr long p2(...) { return 1; }
template <class U> using LB = IL<long, p2(U{})>;
struct M1 { using t = LB<n2::Tag>; static constexpr long o = 3; };
template <class U> struct MD { using t = LB<U>; static constexpr long o = 3; };
