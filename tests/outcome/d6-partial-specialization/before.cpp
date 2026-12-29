using Handle = int*;
namespace app { using Handle = int; }
template<class T> struct Traits { static constexpr int width = 1; };
template<class T> struct Traits<T*> { static constexpr int width = 8; };
namespace old { inline int width() { return Traits<Handle>::width; } }
int use() { return old::width(); }
