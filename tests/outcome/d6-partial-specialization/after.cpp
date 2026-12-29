using Handle = int*;
namespace app { using Handle = int; }
template<class T> struct Traits { static constexpr int width = 1; };
template<class T> struct Traits<T*> { static constexpr int width = 8; };
namespace app { inline int width() { return Traits<Handle>::width; } }
int use() { return app::width(); }
