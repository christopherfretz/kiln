using Count = int;
namespace app { using Count = double; }
struct Box { Box(int, int); Box(double, int); };
namespace old {
template<class T = Count> Box build() { return Box{T{1}, 2}; }
}
Box use() { return old::build(); }
