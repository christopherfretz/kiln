using info = decltype(^^int);
namespace dest { }
namespace legacy { struct T { int m; };
  void on_open(); }
namespace legacy { using namespace dest; using A = T; }
template<info R> concept NotNull = R != info{};
template<info R> requires NotNull<R> void hits() { }
template<class U> struct Box { }; 
void use() { hits<^^legacy::T>(); hits<^^legacy::on_open>(); hits<^^legacy::A>(); hits<^^Box<legacy::T>>(); }
