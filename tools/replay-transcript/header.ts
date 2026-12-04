// Read only the replay header: the network version, the match clock and the
// length. The packets are what the parser cannot read on this build, but the
// header is plain and holds everything a transcript needs about the match.
import fs from 'node:fs';

const { replayInfo } = require('fortnite-replay-parser/src/parse');
const Replay = require('fortnite-replay-parser/src/Classes/Replay');
const GlobalData = require('fortnite-replay-parser/src/utils/globalData');

const file = process.argv[2];
const globalData = new GlobalData({});
const replay = new Replay(fs.readFileSync(file));
const info = replayInfo(replay, globalData);
console.log(JSON.stringify(info, null, 1).slice(0, 1600));
