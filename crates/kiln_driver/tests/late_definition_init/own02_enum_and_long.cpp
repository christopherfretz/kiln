enum class E { x = 5 };
extern const E a;
const E b = a;
const E a = E::x;
namespace n { extern const long l; }
const long l2 = n::l * 2;
const long n::l = 4;
int main(){ return (int)*&b + (int)*&l2; }
