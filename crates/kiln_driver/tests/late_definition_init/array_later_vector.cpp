// A vector or a `_Complex` element of an array completed later is no constant
// either where it initializes a capture, a variable or a member.
typedef int V __attribute__((vector_size(16)));
typedef int E __attribute__((ext_vector_type(2)));
typedef _Complex double D;
typedef _Complex int I;
int peek();
int early = peek();
extern const V v[];
extern const E e[];
extern const D d[];
extern const I i[];
extern const bool c;
const bool c = true;
const V known[] = {{10}, {20}};
auto v_plain = [x = v[1]] { return x; };
auto v_choice = [x = (c ? v[1] : v[2])] { return x; };
auto v_pointer = [x = *(v + 1)] { return x; };
auto v_comma = [x = (0, v[1])] { return x; };
auto v_other = [x = (c ? known[1] : v[1])] { return x; };
auto e_plain = [x = e[1]] { return x; };
auto e_choice = [x = (c ? e[1] : e[2])] { return x; };
auto d_plain = [x = d[1]] { return x; };
auto d_choice = [x = (c ? d[1] : d[2])] { return x; };
auto d_pointer = [x = *(d + 1)] { return x; };
auto i_plain = [x = i[1]] { return x; };
auto i_comma = [x = (0, i[1])] { return x; };
struct M {
  V v;
  D d;
} member = {v[1], d[1]};
V variable = v[1];
extern const V v[] = {{3}, {4}, {5}};
extern const E e[] = {{3}, {4}, {5}};
extern const D d[] = {3, 4, 5};
extern const I i[] = {3, 4, 5};
int peek() {
  return v_plain()[0] + v_choice()[0] + v_pointer()[0] + v_comma()[0] + e_plain()[0] + e_choice()[0] +
         (int)(__real__ d_plain()) + (int)(__real__ d_choice()) + (int)(__real__ d_pointer()) + __real__ i_plain() +
         __real__ i_comma() + member.v[0] + (int)(__real__ member.d) + variable[0];
}
int main() { return early + peek() + v_other()[0]; }
