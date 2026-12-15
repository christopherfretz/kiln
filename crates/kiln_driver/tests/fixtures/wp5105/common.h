// NARROW is int or long. The two choices select long and int respectively.
// Keep the expected values independent of the substitution being measured.
template<class T> struct Guard { Guard() noexcept(sizeof(T) == sizeof(NARROW)); };
template<bool, class T, class F> struct Pick { using type = T; };
template<class T, class F> struct Pick<false, T, F> { using type = F; };
template<int V> struct Result { static constexpr int value = V; };
template<class T, T V> struct IC { static constexpr T value = V; };
using Missed = Pick<noexcept(Guard<long>()), int, long>::type;
#ifdef CLEAN_PARTS
#define CHECK false
#define SELECT long
#define EXPECT(Wide, Narrow) Wide
#else
#define CHECK noexcept(Guard<long>())
#define SELECT Pick<CHECK, int, long>::type
#define EXPECT(Wide, Narrow) (sizeof(NARROW) == sizeof(int) ? Wide : Narrow)
#endif
#define SIZE sizeof(SELECT)
#define ROW(Name, Wide, Narrow, ...) \
  template<class Test> using Name = Result<int(__VA_ARGS__) + 0 * int(sizeof(Test))>; \
  static_assert(Name<int>::value == EXPECT(Wide, Narrow))

using Q = SELECT;
enum E : SELECT { e = 1 };
