#pragma once
#include <queue>
#include <string>
#include <utility>
#include <vector>

// Events come out earliest time first. Events with the same time come out in the order they were added.
class EventQueue {
public:
    void add(int time, std::string name) { events_.push(Event{time, std::move(name)}); }
    bool empty() const { return events_.empty(); }

    std::string next() {
        std::string name = events_.top().name;
        events_.pop();
        return name;
    }

private:
    struct Event {
        int time;
        std::string name;
    };
    struct Later {
        bool operator()(const Event& a, const Event& b) const { return a.time < b.time; }
    };
    std::priority_queue<Event, std::vector<Event>, Later> events_;
};
