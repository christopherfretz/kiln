struct Tag { };
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); }
int hit(...);
template <class T, class U> concept Is = true;
template <class T> concept Yes = true;
template <class T> using Id = T;
template <class T> struct St { using t = T; };
