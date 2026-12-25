// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC -Wl,--no-as-needed,-latomic
//@ stdout: ok
#include <cstdio>
#include <atomic>
#include <memory>
#include <future>
#include <mutex>
#include <shared_mutex>
#include <semaphore>
#include <barrier>
#include <stop_token>
struct S2 {
  int a, b;
};
template class std::atomic<int>;
template class std::atomic<double>;
template class std::atomic<int *>;
template class std::atomic<std::shared_ptr<int>>;
template class std::atomic_ref<int>;
template class std::atomic<S2>;
template class std::future<int>;
template class std::shared_future<int>;
template class std::promise<int>;
template class std::packaged_task<int(int)>;
template class std::unique_lock<std::timed_mutex>;
template class std::scoped_lock<std::mutex, std::mutex>;
template class std::shared_lock<std::shared_timed_mutex>;
template class std::counting_semaphore<4>;
template class std::barrier<>;
template class std::stop_callback<void (*)()>;
int main() { puts("ok"); }
