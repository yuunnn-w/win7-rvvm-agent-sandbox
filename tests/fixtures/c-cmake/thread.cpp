#include <atomic>
#include <iostream>
#include <thread>
int main() {
    std::atomic<int> value{0};
    std::thread worker([&]() { value.store(42); });
    worker.join();
    try { if (value.load() != 42) throw 1; } catch (...) { return 1; }
    std::cout << "cpp-thread-riscv64-ok" << std::endl;
    return 0;
}
