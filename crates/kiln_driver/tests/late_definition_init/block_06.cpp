namespace N { struct D{ int x; constexpr D():x(1){} constexpr ~D(); }; D d; constexpr D::~D(){} }
int main(){ return N::d.x; }
