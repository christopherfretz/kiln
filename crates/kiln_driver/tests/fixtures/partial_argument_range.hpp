template<class> using Void = void;
template<class T> struct allocator {
  using value_type = T;
  template<class> struct rebind { using other = void; };
};
template<class A, class = void> struct Partial;
template<class A> struct Partial<A, Void<typename A::template rebind<int>::other>> {
  using type = typename A::value_type;
};
using Selected = typename Partial<allocator<int>>::type;
