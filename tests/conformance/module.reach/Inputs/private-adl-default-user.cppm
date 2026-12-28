export module private_adl_default_user;
import private_adl_default;
export int from_module() {
  n::S s{1};
  return 10 * f(s, 0) + n::f(s, 0);
}
