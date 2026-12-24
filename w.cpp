import M;
namespace s { namespace d { inline int y() { return 7; } } namespace r { static int g() { return d::y(); } } }
int main() { return s::r::g(); }
