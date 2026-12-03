package com.blainemiller.snapeye.capture

/** Adds two or more 16-bit little-endian PCM streams, clipping instead of wrapping around. */
object PcmMix {
    fun add(into: ShortArray, from: ByteArray, bytes: Int) {
        for (i in 0 until bytes / 2) {
            val s = (from[2 * i].toInt() and 0xFF) or (from[2 * i + 1].toInt() shl 8)
            into[i] = (into[i] + s).coerceIn(-32768, 32767).toShort()
        }
    }
}

/**
 * Several sources (the microphone and the sound other apps play) mixed into one. Each is read on its own
 * thread into a small buffer; [read] mixes whatever is ready, waiting briefly so they stay in step, and a
 * source that is slow or silent is simply left out of that round. Ends when every source has ended.
 */
class MixedSource(private val sources: List<PcmSource>) : PcmSource {
    private class Lane(val src: PcmSource) {
        val buf = ByteArray(1 shl 17)
        var count = 0
        @Volatile var done = false
        @Synchronized fun put(data: ByteArray, n: Int) {
            val keep = minOf(n, buf.size)
            if (count + keep > buf.size) {   // far behind: drop the oldest
                val drop = count + keep - buf.size
                System.arraycopy(buf, drop, buf, 0, count - drop); count -= drop
            }
            System.arraycopy(data, n - keep, buf, count, keep); count += keep
        }
        @Synchronized fun take(out: ByteArray, n: Int): Int {
            val m = minOf(n, count) and 1.inv()
            System.arraycopy(buf, 0, out, 0, m)
            System.arraycopy(buf, m, buf, 0, count - m); count -= m
            return m
        }
        @Synchronized fun available() = count
    }

    private val lock = Object()
    private var lanes: List<Lane> = emptyList()
    private var threads: List<Thread> = emptyList()
    @Volatile private var closed = false

    override fun open() {
        closed = false
        lanes = sources.map { Lane(it) }
        sources.forEach { it.open() }
        threads = lanes.map { lane ->
            Thread({
                val tmp = ByteArray(4096)
                while (!closed) {
                    val n = lane.src.read(tmp)
                    if (n < 0) break
                    if (n > 0) { lane.put(tmp, n); synchronized(lock) { lock.notifyAll() } }
                }
                lane.done = true
                synchronized(lock) { lock.notifyAll() }
            }, "snapeye-mix-lane").also { it.isDaemon = true; it.start() }
        }
    }

    override fun read(buffer: ByteArray): Int {
        val want = buffer.size and 1.inv()
        val deadline = System.nanoTime() + 40_000_000L
        synchronized(lock) {
            while (!closed) {
                val live = lanes.filter { !it.done || it.available() > 0 }
                if (live.isEmpty()) return -1
                if (live.all { it.available() >= want || it.done }) break
                val left = (deadline - System.nanoTime()) / 1_000_000L
                if (left <= 0) break
                lock.wait(left)
            }
        }
        if (closed) return -1
        val sum = ShortArray(want / 2)
        val tmp = ByteArray(want)
        var most = 0
        for (lane in lanes) {
            val n = lane.take(tmp, want)
            PcmMix.add(sum, tmp, n)
            most = maxOf(most, n)
        }
        if (most == 0) return if (lanes.all { it.done && it.available() == 0 }) -1 else 0
        for (i in 0 until most / 2) { buffer[2 * i] = sum[i].toByte(); buffer[2 * i + 1] = (sum[i].toInt() shr 8).toByte() }
        return most
    }

    override fun close() {
        closed = true
        synchronized(lock) { lock.notifyAll() }
        threads.forEach { runCatching { it.join(500) } }
        sources.forEach { runCatching { it.close() } }
    }
}
