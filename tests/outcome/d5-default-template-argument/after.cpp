using Count = int;
namespace app { using Count = double; }
struct Box { Box(int, int); Box(double, int); };
namespace app {
template<class T = Count> struct Unit { T v; };
inline Box build() { return Box{Unit<>{1}.v, 2}; }
}
Box use() { return app::build(); }
