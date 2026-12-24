export module mapping_fold;
export struct Y { static constexpr bool v = true; };
export struct Y2 : Y {};
export struct Z {};
export template <class T> concept V = T::v;
export template <class T> concept Any = true;
export template <class T> concept Ok = sizeof(T) > 0;
export template <class... T> concept All = (Any<typename T::x> && ...);
export template <class T> requires Ok<T> int q(T, int);
export template <class T> requires (Ok<T> && (All<Z, Z> || V<T>)) int q(T, int);
export template <class W> constexpr auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
export template <class W> constexpr int p(long) { return 2; }
export inline constexpr int first = p<Y>(0) * 10 + p<Y>(0);
