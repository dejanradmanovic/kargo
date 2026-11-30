package com.example.repository

import com.example.model.Task
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * The storage seam. A real deployment swaps in a database-backed
 * implementation; the routes and the service never learn the difference.
 */
interface TaskRepository {
    suspend fun all(): List<Task>

    suspend fun find(id: String): Task?

    suspend fun save(task: Task): Task

    suspend fun delete(id: String): Boolean
}

/**
 * Insertion-ordered map behind a mutex.
 *
 * Netty serves requests on several threads, so the map needs the lock even
 * though each handler is a coroutine; `Mutex` rather than `synchronized`
 * because the interface suspends.
 */
class InMemoryTaskRepository(seed: List<Task> = emptyList()) : TaskRepository {
    private val mutex = Mutex()
    private val tasks = LinkedHashMap<String, Task>()

    init {
        seed.forEach { tasks[it.id] = it }
    }

    override suspend fun all(): List<Task> = mutex.withLock { tasks.values.toList() }

    override suspend fun find(id: String): Task? = mutex.withLock { tasks[id] }

    override suspend fun save(task: Task): Task = mutex.withLock {
        tasks[task.id] = task
        task
    }

    override suspend fun delete(id: String): Boolean = mutex.withLock { tasks.remove(id) != null }
}
